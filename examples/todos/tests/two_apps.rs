//! A move from one app to another on the same origin, in a real browser
//! (docs/operations/small-browser-file.md). Run it with:
//! `cargo test -p todos --test two_apps -- --include-ignored`
//!
//! The two apps are small ones of this file. Each has a package name, as each
//! app of `weave::app!()` has: the frame of a page holds it (ADR 0031). No page
//! has an island, so no package is loaded.

use weave::{App, PageRequest, PageResult, View, view};
use weave_browser_test::{Page, TestServer};

type Layout = fn(View) -> View;

/// The header, the title of the page, and the path.
const SHOWN: &str = "[document.querySelector('header').textContent, \
    document.querySelector('h1').textContent, location.pathname].join(' ')";

async fn shop_home(_: PageRequest) -> View {
    view! {
        <h1>"Home"</h1>
        <form method="post" action="/admin/save" data-weave-reload="">
            <button id="save" type="submit">"Save"</button>
        </form>
        <form method="post" action="/admin/move" data-weave-reload="">
            <button id="move" type="submit">"Move"</button>
        </form>
        // A form of the shop, so that the page has the script of forms.
        <form method="post" action="/shop/">
            <button type="submit">"Stay"</button>
        </form>
        <a id="link" href="/admin/">"Admin"</a>
    }
}

/// The home page of an app at the root of the host.
async fn root_home(_: PageRequest) -> View {
    view! {
        <h1>"Home"</h1>
        <a id="link" href="/admin/">"Admin"</a>
        <a id="reload" href="/admin/" data-weave-reload="">"Admin"</a>
    }
}

async fn admin_home(_: PageRequest) -> View {
    view! { <h1>"Home"</h1> }
}

async fn saved(_: PageRequest) -> View {
    view! { <h1>"Saved"</h1> }
}

async fn moved(_: PageRequest) -> PageResult {
    PageResult::Redirect("/done".into())
}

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

fn admin(layout: Layout) -> App {
    App::new()
        .package("admin")
        .layout(layout)
        .route("/", admin_home)
        .route("/save", saved)
        .action("/save", saved)
        .route("/move", saved)
        .action("/move", moved)
        .route("/done", saved)
        .base_path_nested("/admin")
}

/// Both apps in one program, `/shop` and `/admin`.
async fn two(shop: Layout, admin_layout: Layout) -> TestServer {
    let shop = App::new()
        .package("shop")
        .layout(shop)
        .route("/", shop_home)
        .action("/", shop_home)
        .base_path_nested("/shop");
    let router = shop.into_router().merge(admin(admin_layout).into_router());
    TestServer::start(router).await
}

/// Clicks on the page of the shop and expects a new document of the admin app.
async fn moves_to_admin(page: &Page, server: &TestServer, target: &str, shown: &str) {
    page.goto(&server.url("/shop/")).await;
    page.expect("the script of forms", "window.__weaveForms === 1")
        .await;
    page.mark_window().await;
    page.click(target).await;
    page.wait_for("the admin app", &format!("{SHOWN} === '{shown}'"))
        .await;
    page.ensure(!page.window_is_marked().await, "a new document")
        .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_form_with_data_weave_reload_loads_the_other_app() {
    let layouts: [(Layout, Layout); 2] = [(shop_plain, admin_plain), (shop_shell, admin_shell)];
    let page = Page::open().await;
    for (shop, admin) in layouts {
        let server = two(shop, admin).await;
        moves_to_admin(&page, &server, "#save", "Admin Saved /admin/save").await;
        moves_to_admin(&page, &server, "#move", "Admin Saved /admin/done").await;
    }
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_link_to_the_other_app_loads_it() {
    let server = two(shop_shell, admin_shell).await;
    let page = Page::open().await;
    moves_to_admin(&page, &server, "#link", "Admin Home /admin/").await;
    let gets = page.requests();
    let gets = gets.iter().filter(|sent| sent.url.ends_with("/admin/"));
    page.ensure(gets.count() == 1, "one request for the page")
        .await;
}

/// An app at the root has the paths of the other app inside its own paths
/// (ADR 0031, decision 7).
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_link_of_an_app_at_the_root_needs_data_weave_reload_for_one_request() {
    let root = App::new()
        .package("shop")
        .layout(shop_shell)
        .route("/", root_home);
    let router = root.into_router().merge(admin(admin_shell).into_router());
    let server = TestServer::start(router).await;

    for (target, expected) in [("#reload", 1), ("#link", 2)] {
        let page = Page::open().await;
        page.goto(&server.url("/")).await;
        page.mark_window().await;
        page.click(target).await;
        page.wait_for(
            "the admin app",
            &format!("{SHOWN} === 'Admin Home /admin/'"),
        )
        .await;
        page.ensure(!page.window_is_marked().await, "a new document")
            .await;
        let sent = page.requests();
        let sent = sent.iter().filter(|sent| sent.url.ends_with("/admin/"));
        page.ensure(sent.count() == expected, target).await;
    }
}
