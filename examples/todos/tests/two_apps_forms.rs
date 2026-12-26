//! A form of one app that goes to another app on the same origin, in a real
//! browser (ADR 0011, decision 17). Run it with:
//! `cargo test -p todos --test two_apps_forms -- --include-ignored`
//!
//! The shop sends to the admin app, which writes down each run of its actions.
//! No page has an island, so no package is loaded.

use std::sync::{Arc, Mutex, PoisonError};

use axum::Router;
use axum::response::{Html, Redirect};
use axum::routing::post;
use weave::{App, PageRequest, PageResult, View, view};
use weave_browser_test::{Page, PostRule, TestServer};

type Layout = fn(View) -> View;

/// The header, the title of the page, and the path.
const SHOWN: &str = "[document.querySelector('header').textContent, \
    document.querySelector('h1').textContent, location.pathname].join(' ')";

/// Where the two apps are: the prefix of the shop and the one of the admin app.
const PLACES: [(&str, &str); 4] = [
    ("/shop", "/admin"),
    ("", "/admin"),
    ("/shop", ""),
    ("/shop", "/shop/admin"),
];

macro_rules! layout {
    ($name:ident, $title:literal, $($mark:tt)*) => {
        fn $name(page: View) -> View {
            view! {
                <html lang="en">
                    <head><meta charset="utf-8"/><title>$title</title></head>
                    <body><header>$title</header><main $($mark)*>{page}</main></body>
                </html>
            }
        }
    };
}

layout!(shop_plain, "Shop",);
layout!(shop_shell, "Shop", data - weave - shell = "site");
layout!(admin_plain, "Admin",);
layout!(admin_shell, "Admin", data - weave - shell = "site");

/// With and without a shell. The two shells have the same name.
const LAYOUTS: [(Layout, Layout); 4] = [
    (shop_plain, admin_plain),
    (shop_shell, admin_shell),
    (shop_plain, admin_shell),
    (shop_shell, admin_plain),
];

/// What the actions of an app got, one text for each run.
#[derive(Clone, Default)]
struct Runs(Arc<Mutex<Vec<String>>>);

impl Runs {
    fn add(&self, run: String) {
        let mut runs = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        runs.push(run);
    }

    fn take(&self) -> Vec<String> {
        std::mem::take(&mut *self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

/// The path and all that the form of the tests can send.
fn sent(request: &PageRequest) -> String {
    let mut out = request.path().to_owned();
    for name in ["word", "submit", "action", "method", "added", "via"] {
        if let Some(value) = request.form(name) {
            out.push_str(&format!(" {name}={value:?}"));
        }
    }
    for file in request.files("file") {
        out.push_str(&format!(
            " file={}:{:?}",
            file.file_name(),
            String::from_utf8_lossy(file.bytes())
        ));
    }
    out
}

fn forms(own: &str, other: &str) -> View {
    let to = |path: &str| format!("{other}{path}");
    view! {
        <h1>"Home"</h1>
        <form method="post" action=to("/save")>
            <input id="word" name="word" value="ada"/>
            <button id="save" type="submit" name="via" value="save">"Save"</button>
            <button id="move" type="submit" formaction=to("/move")>"Move"</button>
            <button id="raw" type="submit" formaction=to("/raw")>"Raw"</button>
        </form>
        <form method="post" action=format!("{own}/own")>
            <button id="own" type="submit" name="via" value="own">"Own"</button>
        </form>
        <a id="two" href=format!("{own}/two")>"Two"</a>
        <a id="link" href=to("/")>"Other"</a>
    }
}

/// An app with the forms of the tests on its home page.
fn app(base: &'static str, other: &'static str, layout: Layout, runs: &Runs) -> App {
    let run = |answer: fn() -> PageResult| {
        let runs = runs.clone();
        move |request: PageRequest| {
            runs.add(sent(&request));
            async move { answer() }
        }
    };
    let saved = || PageResult::from(view! { <h1>"Saved"</h1> });
    App::new()
        .layout(layout)
        .route("/", move |_: PageRequest| async move { forms(base, other) })
        .route("/two", |_: PageRequest| async {
            view! { <h1>"Two"</h1> }
        })
        .route("/done", |_: PageRequest| async {
            view! { <h1>"Done"</h1> }
        })
        .route("/own", |_: PageRequest| async {
            view! { <h1>"Own"</h1> }
        })
        .action("/own", run(|| view! { <h1>"Own"</h1> }.into()))
        .route("/save", |_: PageRequest| async {
            view! { <h1>"Get"</h1> }
        })
        .action("/save", run(saved))
        .route("/move", |_: PageRequest| async {
            view! { <h1>"Get"</h1> }
        })
        .action("/move", run(|| PageResult::Redirect("/done".into())))
        .base_path_nested(base)
}

struct Two {
    server: TestServer,
    page: Page,
    shop: Runs,
    admin: Runs,
}

impl Two {
    fn router(
        (shop, admin): (&'static str, &'static str),
        layouts: (Layout, Layout),
        runs: (&Runs, &Runs),
    ) -> Router {
        let one = app(shop, admin, layouts.0, runs.0);
        let two = app(admin, shop, layouts.1, runs.1);
        one.into_router().merge(two.into_router())
    }

    async fn new(place: (&'static str, &'static str), layouts: (Layout, Layout)) -> Self {
        let (shop, admin) = (Runs::default(), Runs::default());
        let router = Self::router(place, layouts, (&shop, &admin));
        Self {
            server: TestServer::start(router).await,
            page: Page::open().await,
            shop,
            admin,
        }
    }

    /// Opens a page with a script of forms.
    async fn open(&self, path: &str) {
        self.page.goto(&self.server.url(path)).await;
        self.page
            .expect("the script of forms", "window.__weaveForms === 1")
            .await;
        self.page.mark_window().await;
    }

    /// Waits for a page in a new document, which nothing replaces later.
    async fn loads(&self, shown: &str) {
        self.shows(shown).await;
        self.page
            .ensure(!self.page.window_is_marked().await, "a new document")
            .await;
    }

    async fn shows(&self, shown: &str) {
        self.page
            .wait_for(
                shown,
                &format!("document.readyState === 'complete' && {SHOWN} === '{shown}'"),
            )
            .await;
    }
}

fn home(base: &str) -> String {
    format!("{base}/")
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_form_loads_the_other_app_and_its_action_runs_one_time() {
    for place in PLACES {
        for layouts in LAYOUTS {
            let two = Two::new(place, layouts).await;
            let (shop, admin) = place;
            two.open(&home(shop)).await;
            two.page.click("#save").await;
            two.loads(&format!("Admin Saved {admin}/save")).await;
            let got = two.admin.take();
            let path = if admin.is_empty() {
                "/save"
            } else {
                got[0].split(' ').next().unwrap()
            };
            assert_eq!(
                got,
                [format!("{path} word=\"ada\" via=\"save\"")],
                "{place:?}"
            );

            two.open(&home(shop)).await;
            two.page.click("#move").await;
            two.loads(&format!("Admin Done {admin}/done")).await;
            assert_eq!(two.admin.take().len(), 1, "{place:?}");
            assert_eq!(two.shop.take(), [""; 0], "{place:?}");
        }
    }
}

/// Each of the two apps, in each place.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_form_inside_one_app_keeps_the_document_and_is_sent_one_time() {
    for (shop, admin) in PLACES {
        for layouts in [
            (shop_plain as Layout, admin_plain as Layout),
            (shop_shell, admin_shell),
        ] {
            let two = Two::new((shop, admin), layouts).await;
            for (title, base, runs) in [("Shop", shop, &two.shop), ("Admin", admin, &two.admin)] {
                two.open(&home(base)).await;
                let before = two.page.posts().len();
                two.page.click("#own").await;
                two.shows(&format!("{title} Own {base}/own")).await;
                two.page
                    .ensure(two.page.window_is_marked().await, "the same document")
                    .await;
                two.page
                    .ensure(two.page.posts().len() == before + 1, "one post")
                    .await;
                assert_eq!(runs.take().len(), 1, "{title} {base}");
            }
        }
    }
}

/// The page of the shop can have another referrer policy. With `origin`, the
/// `Referer` of a request has no path.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_referrer_policy_of_the_page_changes_nothing() {
    for (shop, admin) in [("", "/admin"), ("/shop", "/shop/admin")] {
        let two = Two::new((shop, admin), (shop_plain, admin_plain)).await;
        let policy = "document.head.append(Object.assign(document.createElement('meta'), \
             {name: 'referrer', content: 'origin'}))";
        two.open(&home(shop)).await;
        two.page.eval(policy).await;
        two.page.click("#save").await;
        two.loads(&format!("Admin Saved {admin}/save")).await;
        assert_eq!(two.admin.take().len(), 1);

        two.open(&home(admin)).await;
        two.page.eval(policy).await;
        two.page.click("#own").await;
        two.shows(&format!("Admin Own {admin}/own")).await;
        two.page
            .ensure(two.page.window_is_marked().await, "the same document")
            .await;
        assert_eq!(two.admin.take().len(), 1);
    }
}

/// A form whose fields have the names of the properties of a form, with a file.
/// Handlers of the app count the `submit` events and add a field.
const HARD_FORM: &str = "(() => {
    const f = document.querySelector('form');
    f.enctype = 'multipart/form-data';
    for (const name of ['submit', 'action', 'method', 'word']) {
        const i = document.createElement('textarea');
        i.name = name; i.value = `${name} \"é\\n&`;
        f.append(i);
    }
    const file = document.createElement('input'), data = new DataTransfer();
    data.items.add(new File(['one\\ntwo'], 'a \"b\".txt', {type: 'text/plain'}));
    file.type = 'file'; file.name = 'file'; file.files = data.files;
    f.append(file);
    sessionStorage.presses = 0;
    document.addEventListener('submit', () => sessionStorage.presses++);
    document.addEventListener('formdata', e => e.formData.append('added', 'yes'));
})()";

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_other_app_gets_what_the_browser_would_send() {
    for layouts in [
        (shop_plain as Layout, admin_plain as Layout),
        (shop_shell, admin_shell),
    ] {
        let two = Two::new(("", "/admin"), layouts).await;
        let mut got = Vec::new();
        for reload in ["true", "false"] {
            for button in ["#save", "#move"] {
                two.open("/").await;
                two.page.eval(HARD_FORM).await;
                two.page
                    .eval(&format!(
                        "document.querySelector('form').toggleAttribute('data-weave-reload', {reload})"
                    ))
                    .await;
                two.page.click(button).await;
                let title = if button == "#save" {
                    "Saved /admin/save"
                } else {
                    "Done /admin/done"
                };
                two.loads(&format!("Admin {title}")).await;
                two.page
                    .expect("one `submit` event", "sessionStorage.presses === '1'")
                    .await;
                let runs = two.admin.take();
                assert_eq!(runs.len(), 1, "{runs:?}");
                got.extend(runs);
            }
        }
        assert_eq!(got[..2], got[2..]);
        for part in [
            "added=\"yes\"",
            "file=",
            "one\\ntwo",
            "via=\"save\"",
            "submit=\"",
        ] {
            assert!(got[0].contains(part), "{part}: {got:?}");
        }
    }
}

/// The names of the files, as a form without an `enctype` sends them.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_urlencoded_form_sends_the_name_of_its_file_to_the_other_app() {
    let two = Two::new(("", "/admin"), (shop_plain, admin_plain)).await;
    two.open("/").await;
    two.page.eval(HARD_FORM).await;
    two.page
        .eval(
            "const f = document.querySelector('form'); f.enctype = ''; \
             document.querySelector('[type=file]').name = 'via'; \
             document.getElementById('save').name = ''",
        )
        .await;
    two.page.click("#save").await;
    two.loads("Admin Saved /admin/save").await;
    let runs = two.admin.take();
    assert_eq!(runs.len(), 1, "{runs:?}");
    assert!(runs[0].contains("via=\"a \\\"b\\\".txt\""), "{runs:?}");
}

/// The fields of the press count, and not a change while the post was on its
/// way.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_change_after_the_press_does_not_count() {
    for layouts in [
        (shop_plain as Layout, admin_plain as Layout),
        (shop_shell, admin_shell),
    ] {
        let two = Two::new(("", "/admin"), layouts).await;
        two.open("/").await;
        two.page.on_path("/admin/save", PostRule::Hold);
        two.page.click("#save").await;
        two.page.wait_for_posts(1).await;
        two.page
            .eval("document.getElementById('word').value = 'later'")
            .await;
        two.page.on_path("/admin/save", PostRule::Send);
        two.page.release_requests();
        two.loads("Admin Saved /admin/save").await;
        let runs = two.admin.take();
        assert_eq!(runs.len(), 1, "{runs:?}");
        assert!(runs[0].contains("word=\"ada\""), "{runs:?}");
    }
}

/// The first request fails: nothing is sent again by itself.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_lost_post_is_not_sent_again() {
    for layouts in [
        (shop_plain as Layout, admin_plain as Layout),
        (shop_shell, admin_shell),
    ] {
        let two = Two::new(("", "/admin"), layouts).await;
        two.open("/").await;
        two.page.on_path("/admin/save", PostRule::Fail);
        two.page.click("#save").await;
        two.page
            .wait_for(
                "the error state",
                "document.querySelector('form').dataset.weaveError === 'network'",
            )
            .await;
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        two.page
            .ensure(two.page.posts().len() == 1, "one post")
            .await;
        two.page
            .ensure(two.page.window_is_marked().await, "the same document")
            .await;
        assert_eq!(two.admin.take(), [""; 0]);

        two.page.on_path("/admin/save", PostRule::Send);
        two.page.click("#save").await;
        two.loads("Admin Saved /admin/save").await;
        assert_eq!(two.admin.take().len(), 1);
    }
}

/// On a marked page the user can go to another region while the post is on its
/// way. The server gets the post, and the region stays (ADR 0031, decision 21).
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn after_a_click_the_other_app_still_gets_the_post_one_time() {
    let two = Two::new(("", "/admin"), (shop_shell, admin_shell)).await;
    two.open("/").await;
    two.page.on_path("/admin/save", PostRule::Hold);
    two.page.click("#save").await;
    two.page.wait_for_posts(1).await;
    two.page.click("#two").await;
    two.shows("Shop Two /two").await;
    two.page.on_path("/admin/save", PostRule::Send);
    two.page.release_requests();
    two.page.wait_for_posts(2).await;
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    two.shows("Shop Two /two").await;
    two.page
        .ensure(two.page.window_is_marked().await, "the same document")
        .await;
    let runs = two.admin.take();
    assert_eq!(runs.len(), 1, "{runs:?}");
    assert!(runs[0].contains("word=\"ada\""), "{runs:?}");
}

/// Back shows the page of the form, and the form works again.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn back_from_the_other_app_shows_the_form_and_it_works_again() {
    for layouts in [
        (shop_plain as Layout, admin_plain as Layout),
        (shop_shell, admin_shell),
    ] {
        let two = Two::new(("", "/admin"), layouts).await;
        two.open("/").await;
        for _ in 0..2 {
            two.page.click("#save").await;
            two.shows("Admin Saved /admin/save").await;
            assert_eq!(two.admin.take().len(), 1);
            two.page.eval("history.back()").await;
            two.shows("Shop Home /").await;
            two.page
                .expect(
                    "a form that is not busy, and no form of the script",
                    "!document.querySelector('[aria-busy],[aria-disabled],body>form')",
                )
                .await;
        }
    }
}

/// A route of `App::merge` has no action, but it is of the other app too.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_route_that_the_other_app_merged_runs_one_time() {
    let (shop, admin) = (Runs::default(), Runs::default());
    let raw = admin.clone();
    let merged = Router::new().route(
        "/raw",
        post(move |body: String| async move {
            raw.add(body);
            Html("<header>Admin</header><h1>Raw</h1>")
        }),
    );
    let one = app("", "/admin", shop_plain, &shop);
    let two = app("/admin", "", admin_plain, &admin).merge(merged);
    let two = Two {
        server: TestServer::start(one.into_router().merge(two.into_router())).await,
        page: Page::open().await,
        shop,
        admin,
    };
    two.open("/").await;
    two.page.click("#raw").await;
    two.loads("Admin Raw /admin/raw").await;
    assert_eq!(two.admin.take(), ["word=ada"]);
}

/// A redirect with 307 sends the post on. The other app refuses that one, and
/// the action before it must not run again.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_post_that_a_redirect_sends_on_runs_each_action_one_time() {
    for (shop_base, admin_base) in [("", "/admin"), ("/shop", "/admin")] {
        for layouts in [
            (shop_plain as Layout, admin_plain as Layout),
            (shop_shell, admin_shell),
        ] {
            let (shop, admin) = (Runs::default(), Runs::default());
            let on = |to: String, runs: Runs| {
                post(move |body: String| async move {
                    runs.add(body);
                    Redirect::temporary(&to)
                })
            };
            let merged = Router::new()
                .route("/away", on(format!("{admin_base}/save"), shop.clone()))
                .route("/inside", on(format!("{shop_base}/own"), shop.clone()));
            let one = app(shop_base, admin_base, layouts.0, &shop).merge(merged);
            let two = app(admin_base, shop_base, layouts.1, &admin);
            let two = Two {
                server: TestServer::start(one.into_router().merge(two.into_router())).await,
                page: Page::open().await,
                shop,
                admin,
            };
            let press = |path: &str| {
                format!(
                    "document.getElementById('save').setAttribute('formaction', '{shop_base}{path}')"
                )
            };
            two.open(&home(shop_base)).await;
            two.page.eval(&press("/away")).await;
            two.page.click("#save").await;
            two.loads(&format!("Admin Saved {admin_base}/save")).await;
            assert_eq!(two.shop.take().len(), 1, "{shop_base}");
            let runs = two.admin.take();
            assert_eq!(runs.len(), 1, "{shop_base}");
            assert!(runs[0].contains("word=\"ada\""), "{runs:?}");

            two.open(&home(shop_base)).await;
            two.page.eval(&press("/inside")).await;
            two.page.click("#save").await;
            two.shows(&format!("Shop Own {shop_base}/own")).await;
            two.page
                .ensure(two.page.window_is_marked().await, "the same document")
                .await;
            assert_eq!(two.shop.take().len(), 2, "{shop_base}");
        }
    }
}

/// The browser sends the second request. Until its answer is there, the form is
/// busy, as before the refusal.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_second_press_while_the_other_app_works_is_ignored() {
    for layouts in [
        (shop_plain as Layout, admin_plain as Layout),
        (shop_shell, admin_shell),
    ] {
        let (shop, admin) = (Runs::default(), Runs::default());
        let slow = admin.clone();
        let merged = Router::new().route(
            "/raw",
            post(move |body: String| async move {
                slow.add(body);
                tokio::time::sleep(std::time::Duration::from_secs(3)).await;
                Html("<header>Admin</header><h1>Raw</h1>")
            }),
        );
        let one = app("", "/admin", layouts.0, &shop);
        let two = app("/admin", "", layouts.1, &admin).merge(merged);
        let two = Two {
            server: TestServer::start(one.into_router().merge(two.into_router())).await,
            page: Page::open().await,
            shop,
            admin,
        };
        two.open("/").await;
        // The page does it, because Chromium gives a test no answer while the
        // next page is on its way. The second form is the one of the script.
        two.page
            .eval(
                "(() => {
                    const raw = document.getElementById('raw'), form = raw.form;
                    const note = name => sessionStorage[name] = form.getAttribute('aria-busy');
                    addEventListener('formdata', e => e.target === form || sessionStorage.sent || setTimeout(() => {
                        note('sent');
                        // The page can end to load only now. Nobody came back to it.
                        dispatchEvent(new PageTransitionEvent('pageshow'));
                        setTimeout(() => { note('shown'); raw.click() }, 100);
                    }, 100), true);
                    raw.click();
                })()",
            )
            .await;
        two.loads("Admin Raw /admin/raw").await;
        assert_eq!(two.admin.take(), ["word=ada"]);
        let notes = "[sessionStorage.sent, sessionStorage.shown].join()";
        let notes = two.page.eval(notes).await;
        assert_eq!(notes, "true,true");
    }
}

/// The typing error is not an `enctype`, so the browser sends the form, without
/// the content of the file.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_wrong_enctype_is_left_to_the_browser() {
    for layouts in [
        (shop_plain as Layout, admin_plain as Layout),
        (shop_shell, admin_shell),
    ] {
        let two = Two::new(("/shop", "/admin"), layouts).await;
        two.open("/shop/").await;
        two.page
            .eval("document.querySelectorAll('form')[1].setAttribute('enctype', 'multipart-form-data')")
            .await;
        two.page.click("#own").await;
        two.loads("Shop Own /shop/own").await;
        assert_eq!(two.shop.take().len(), 1);
    }
}

/// An older Weave does not refuse. Its action has run when the answer comes, so
/// a page is put into this document, as before. A redirect loads the page.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_program_that_does_not_refuse_runs_its_action_one_time() {
    const DONE: &str = "<!DOCTYPE html><html><head><title>Admin</title>\
        <meta name=\"weave-base-path\" content=\"/admin\"></head>\
        <body><header>Admin</header><main><h1>Done</h1></main></body></html>";
    for layout in [shop_plain as Layout, shop_shell] {
        let (shop, admin) = (Runs::default(), Runs::default());
        let (save, away) = (admin.clone(), admin.clone());
        let older = Router::new()
            .route(
                "/admin/save",
                post(move |body: String| async move {
                    save.add(body);
                    Html(DONE.replace("Done", "Saved"))
                }),
            )
            .route(
                "/admin/move",
                post(move |body: String| async move {
                    away.add(body);
                    Redirect::to("/admin/done")
                }),
            )
            .route("/admin/done", axum::routing::get(|| async { Html(DONE) }));
        let one = app("", "/admin", layout, &shop);
        let two = Two {
            server: TestServer::start(one.into_router().merge(older)).await,
            page: Page::open().await,
            shop,
            admin,
        };
        two.open("/").await;
        two.page.click("#save").await;
        two.shows("Shop Saved /admin/save").await;
        assert_eq!(two.admin.take(), ["word=ada&via=save"]);

        two.open("/").await;
        two.page.click("#move").await;
        two.loads("Admin Done /admin/done").await;
        assert_eq!(two.admin.take(), ["word=ada"]);
    }
}

/// The comment of issue 234: no app has a package name, and the shells have the
/// same name.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_link_of_an_app_at_the_root_loads_the_other_app_without_package_names() {
    let two = Two::new(("", "/admin"), (shop_shell, admin_shell)).await;
    two.open("/").await;
    two.page.click("#link").await;
    two.loads("Admin Home /admin/").await;
}
