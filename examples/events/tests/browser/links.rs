//! Links that swap the region, in a headless Chromium (ADR 0031).
//!
//! The app of these tests has a shell with a menu, a field and an island with an
//! event stream, and `<main>` is in an element that scrolls. The policy has
//! strict style attributes.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use axum::Router;
use axum::extract::{Request, State};
use axum::http::{StatusCode, header};
use axum::middleware::{Next, from_fn_with_state};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::get;
use events::islands::lab::{Lab, LabProps};
use events::islands::status::{Status, StatusProps};
use serde::{Deserialize, Serialize};
use tokio::sync::Notify;
use weave::{
    App, Csp, PageRequest, PageResult, Security, Sessions, SigningKey, Suspense, SuspenseProps,
    View, el, view,
};
use weave_browser_test::{Page, TestServer};

use super::hub::Hub;
use super::{clean, island_ready, pkg_dir, state};

weave::styles!(layout, "css/links.css");
weave::styles!(part, "css/part.css");

/// How the app is below a path.
#[derive(Clone, Copy, PartialEq)]
pub enum Base {
    Root,
    /// `App::base_path`, behind a proxy that takes the prefix away.
    Stripped,
    /// `App::base_path_nested`.
    Nested,
}

impl Base {
    pub fn prefix(self) -> &'static str {
        match self {
            Base::Root => "",
            Base::Stripped | Base::Nested => "/team",
        }
    }
}

/// What a test changes in the server while the browser is on a page.
#[derive(Clone, Default)]
pub struct Switches {
    /// `/doc` answers "not found".
    pub gone: Arc<AtomicBool>,
    /// A new deployment: the head of each page has another stylesheet.
    pub deployed: Arc<AtomicBool>,
    /// A page load of `/doc`, not the request of a click, waits for `open`.
    pub hang: Arc<AtomicBool>,
    pub open: Arc<Notify>,
    /// A page load of `/reports` or `/doc` gets the status 204, so the browser
    /// stays on its page, as after a `beforeunload` that the user refused.
    pub stay: Arc<AtomicBool>,
    /// While it is true, a page load of `/auto` gets no answer.
    pub hold: Arc<AtomicBool>,
    /// The posts that the server got.
    pub posts: Arc<AtomicUsize>,
    /// The answer to a post waits for this, when the post asks for it.
    pub send: Arc<Notify>,
    /// A header of the answer to a request of the script for `/doc`.
    pub header: Arc<Mutex<Option<(&'static str, &'static str)>>>,
    /// `/doc` redirects to this address, and a post of `abroad` too.
    pub abroad: Arc<Mutex<Option<String>>>,
}

fn read<T: Clone>(value: &Mutex<Option<T>>) -> Option<T> {
    value.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

/// The links of the menu: the id, the path and the text.
const MENU: [(&str, &str, &str); 3] = [
    ("to-home", "/", "Home"),
    ("to-reports", "/reports", "Reports"),
    ("to-doc", "/doc", "Doc"),
];

#[derive(Clone)]
pub struct Site {
    pub base: Base,
    pub switches: Switches,
    /// The app has no content security policy, so only the script stops what
    /// a test checks.
    pub open_policy: bool,
    /// A late part of the layout has a `<main>` before the marked one.
    pub aside: bool,
    /// The shell has no island.
    pub quiet: bool,
    /// `App::enhance_forms(false)`.
    pub plain_forms: bool,
}

impl Site {
    pub fn url(&self, path: &str) -> String {
        let prefix = self.base.prefix();
        // The home of an app below a path has no `/` at the end.
        match path.strip_prefix('/') {
            Some(rest)
                if !prefix.is_empty() && (rest.is_empty() || rest.starts_with(['?', '#'])) =>
            {
                format!("{prefix}{rest}")
            }
            _ => format!("{prefix}{path}"),
        }
    }

    pub fn link(&self, id: &str, path: &str) -> View {
        let (id, href) = (id.to_owned(), self.url(path));
        view! { <a id=id href=href>"link"</a> }
    }

    /// A page of the shell `shell`. `path` is the one of the menu.
    pub fn page(&self, shell: &str, path: &str, title: &str, body: View) -> View {
        let menu: Vec<View> = MENU
            .iter()
            .map(|(id, to, text)| {
                let link = el("a").attr("id", *id).attr("href", self.url(to));
                let link = if *to == path {
                    link.attr("aria-current", "page")
                } else {
                    link
                };
                View::from(link.child(*text))
            })
            .collect();
        let deployed = self.switches.deployed.load(Ordering::SeqCst).then(|| {
            view! { <link rel="stylesheet" href=self.url("/new.css")/> }
        });
        let main = el("main")
            .attr("data-weave-shell", shell.to_owned())
            .child(body);
        let title = title.to_owned();
        let canonical = self.url(path);
        // `event_source` puts the base path in front itself.
        let (feed, outside) = ("/shell-feed".to_owned(), "/outside".to_owned());
        let aside = self.aside.then(|| {
            let content = async {
                view! { <main><h1>"Aside"</h1></main> }
            };
            view! { <Suspense fallback="…" content={content}/> }
        });
        let lab = (!self.quiet).then(|| view! { <Lab url=feed outside=outside/> });
        view! {
            <html lang="en">
                <head>
                    <meta charset="utf-8"/>
                    // A tracking pixel, as pages often have one.
                    <noscript><img src="/pixel"/><meta name="robots" content="noindex"/></noscript>
                    <title>{title.clone()}</title>
                    <meta name="description" content=title/>
                    <link rel="canonical" href=canonical/>
                    {deployed}
                </head>
                <body>
                    <nav>{menu}<input id="search"/></nav>
                    <div id="shell">{lab}</div>
                    <div id="aside">{aside}</div>
                    <div id="scroller" class=layout::scroller>{main}</div>
                    <div class=layout::tall></div>
                </body>
            </html>
        }
    }

    fn console(&self, path: &str, title: &str, body: View) -> View {
        self.page("console", path, title, body)
    }

    fn home(&self) -> View {
        let body = view! {
            <h1>"Home"</h1>
            {self.link("next", "/reports")}
            {self.link("jump", "/#end")}
            {self.link("there", "/reports#end")}
            <div class=layout::tall></div>
            <p id="end">"end"</p>
            <div class=layout::tall></div>
        };
        self.console("/", "Home", body)
    }

    fn reports(&self) -> View {
        let feed = "/page-feed".to_owned();
        let body = view! {
            <h1>"Reports"</h1>
            <p id="styled" class=part::part>"styled"</p>
            <div id="status"><Status url=feed act="".to_owned()/></div>
            {self.link("home", "/")}
            <div class=layout::tall></div>
            <p id="end">"end"</p>
            <p id="café">"café"</p>
            <div class=layout::tall></div>
        };
        self.console("/reports", "Reports", body)
    }

    fn forms(&self) -> View {
        let action = self.url("/form");
        let button = |id: &str| {
            let (id, value) = (id.to_owned(), id.to_owned());
            view! { <button id=id name="to" value=value>"Send"</button> }
        };
        let body = view! {
            <h1>"Form"</h1>
            <form method="post" action=action>
                <input name="text" id="text-field"/>
                {button("stay")}
                {button("wait")}
                {button("home")}
                {button("login")}
                {button("plain")}
                {button("other")}
                {button("script")}
                {button("abroad")}
                {button("reports")}
                {button("fragment")}
                {button("wait-notes")}
            </form>
            {self.link("away", "/reports")}
            <a id="hash" href="#end">"end"</a>
            <p id="end">"end"</p>
        };
        self.console("/form", "Form", body)
    }

    async fn post(self, request: PageRequest) -> PageResult {
        self.switches.posts.fetch_add(1, Ordering::SeqCst);
        match request.form("to") {
            Some("wait") => {
                self.switches.send.notified().await;
                let body = view! { <h1 id="late">"Late answer"</h1> };
                self.console("/form", "Late", body).into()
            }
            Some("home") => PageResult::Redirect("/?saved".to_owned()),
            Some("login") => PageResult::Redirect("/login".to_owned()),
            Some("plain") => PageResult::Redirect("/plain".to_owned()),
            Some("reports") => PageResult::Redirect("/reports".to_owned()),
            Some("abroad") => {
                PageResult::ExternalRedirect(read(&self.switches.abroad).unwrap_or_default())
            }
            // An answer that is no page.
            Some("fragment") => {
                PageResult::from(view! { <p id="bad">"bad input"</p> }).status(422)
            }
            Some("wait-notes") => {
                self.switches.send.notified().await;
                PageResult::Redirect("/notes".to_owned())
            }
            // A view of another shell, without a redirect.
            Some("other") => self
                .page(
                    "other",
                    "/form",
                    "Other",
                    view! { <h1 id="other">"Other"</h1> <form method="post" action=self.url("/form")><button id="home" name="to" value="home">"Home"</button></form> },
                )
                .into(),
            // What a whole page would not run.
            Some("script") => {
                let body = view! {
                    <weave::Head><meta name="extra" http-equiv="refresh" content="600"/></weave::Head>
                    <h1 id="scripted">"Scripted"</h1>
                    <script>"window.ran = 1"</script>
                    <script type="module">"window.ran = 2"</script>
                    <script type="application/ld+json">"{\"a\":\"<noscript>\"}"</script>
                    <noscript><img id="hidden-image" src="/never"/></noscript>
                };
                self.console("/form", "Scripted", body).into()
            }
            _ => {
                let body = view! {
                    <h1 id="sent">"Sent"</h1>
                    <form method="post" action=self.url("/form")><input id="again-field" name="text"/><button id="again" name="to" value="stay">"Again"</button></form>
                    {self.link("away", "/reports")}
                };
                self.console("/form", "Sent", body).into()
            }
        }
    }

    /// The pages, without the routes that are not pages of weave.
    pub fn router(&self, feeds: Router) -> Router {
        self.app().merge(feeds).into_router()
    }

    fn app(&self) -> App {
        let site = |run: fn(&Site) -> View| {
            let site = self.clone();
            move |_: PageRequest| {
                let view = run(&site);
                async move { view }
            }
        };
        let (doc, action, bare) = (self.clone(), self.clone(), self.clone());
        let security = if self.open_policy {
            Security::new()
        } else {
            Security::new().csp(Csp::new().strict_style_attributes())
        };
        // Not `events::app()`: it has a page at `/`.
        let app = App::new()
            .package("events")
            .with_islands()
            .package_dir(pkg_dir())
            .security(security)
            .route("/", site(Site::home))
            .route("/reports", site(Site::reports))
            .route("/form", site(Site::forms))
            .action("/form", move |request| action.clone().post(request))
            .route("/doc", move |request: PageRequest| {
                let site = doc.clone();
                async move {
                    if site.switches.hang.load(Ordering::SeqCst)
                        && request.header("sec-fetch-dest") == Some("document")
                    {
                        site.switches.open.notified().await;
                    }
                    if site.switches.gone.load(Ordering::SeqCst) {
                        return PageResult::NotFound;
                    }
                    let body = view! {
                        <h1>"Doc"</h1>
                        <a id="part" href="#end">"part"</a>
                        {site.link("fragment", "/doc#end")}
                        {site.link("self", "/doc")}
                        {site.link("out", "/reports")}
                        <p id="end">"end"</p>
                    };
                    site.console("/doc", "Doc", body).into()
                }
            })
            .route("/switch", |request: PageRequest| async move {
                let user = User { name: "bob".to_owned() };
                request
                    .start_session(&user)
                    .map(|cookie| PageResult::from(view! { <p>"bob"</p> }).cookie(cookie))
            })
            // No `<h1>`.
            .route("/bare", move |_: PageRequest| {
                let view = bare.console("/bare", "Bare", view! { <p>"bare"</p> });
                async move { view }
            })
            .route("/invalid", site(|site| {
                let body = view! { <h1>"Invalid"</h1> <input id="wrong" aria-invalid="true"/> };
                site.console("/invalid", "Invalid", body)
            }))
            .route("/auto", site(|site| {
                let body = view! { <h1>"Auto"</h1> <input id="auto" autofocus="true"/> };
                site.console("/auto", "Auto", body)
            }))
            // A login page: a shell of its own.
            .route("/login", site(|site| {
                let action = site.url("/form");
                let body = view! {
                    <h1>"Login"</h1>
                    <form method="post" action=action><button id="enter" name="to" value="home">"Enter"</button></form>
                };
                site.page("login", "/login", "Login", body)
            }))
            // The same, with a `<style>` in the region: it has no frame.
            .route("/bare-login", site(|site| {
                let action = site.url("/form");
                let body = view! {
                    <style>"h1{margin:0}"</style>
                    <h1>"Login"</h1>
                    <form method="post" action=action><button id="enter" name="to" value="home">"Enter"</button></form>
                };
                site.page("login", "/bare-login", "Login", body)
            }))
            // A page without the attribute.
            .route("/plain", site(|_| {
                view! { <html><head><title>"Plain"</title></head><body><main><h1 id="plain">"Plain"</h1></main></body></html> }
            }))
            // A stylesheet of its own: another frame.
            .route("/styled", site(|site| {
                let body = view! { <h1>"Styled"</h1> };
                let mut view = site.console("/styled", "Styled", body);
                let link = view! { <weave::Head><link rel="stylesheet" href=site.url("/new.css")/></weave::Head> };
                view = view! { {link}{view} };
                view
            }));
        let old = self.clone();
        let app = app.route("/old", move |_: PageRequest| {
            let target = old.url("/doc");
            async move { PageResult::Redirect(target) }
        });
        let late = self.clone();
        let app = app.route("/late", move |_: PageRequest| {
            let content = async {
                tokio::task::yield_now().await;
                view! { <p id="late-part">"late"</p> }
            };
            let body = view! {
                <h1>"Late"</h1>
                <Suspense fallback="…" content={content}/>
            };
            let view = late.console("/late", "Late", body);
            async move { view }
        });
        let app = app.enhance_forms(!self.plain_forms);
        match self.base {
            Base::Root => app,
            Base::Stripped => app.base_path("/team"),
            Base::Nested => app.base_path_nested("/team"),
        }
    }
}

pub struct Run {
    pub server: TestServer,
    pub page: Page,
    pub hub: Hub,
    pub page_hub: Hub,
    pub site: Site,
}

impl Run {
    pub fn url(&self, path: &str) -> String {
        self.server.url(&self.site.url(path))
    }
}

/// What the test changes in the answers: a page load of `/reports` or `/doc`
/// that gets 204, a redirect of `/doc` and a header for the script.
async fn alter(State(switches): State<Switches>, request: Request, next: Next) -> Response {
    let path = request.uri().path();
    let doc = path.ends_with("/doc");
    let document = request
        .headers()
        .get("sec-fetch-dest")
        .is_some_and(|value| value == "document");
    let page = doc || path.ends_with("/reports") || path.ends_with("/notes");
    if document && page && switches.stay.load(Ordering::SeqCst) {
        return StatusCode::NO_CONTENT.into_response();
    }
    while document && path.ends_with("/auto") && switches.hold.load(Ordering::SeqCst) {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    if let Some(target) = read(&switches.abroad).filter(|_| doc) {
        return Redirect::temporary(&target).into_response();
    }
    let mut response = next.run(request).await;
    if let Some((name, value)) = read(&switches.header).filter(|_| doc && !document) {
        response.headers_mut().insert(
            header::HeaderName::from_static(name),
            header::HeaderValue::from_static(value),
        );
    }
    response
}

/// The routes that are not pages of weave.
pub fn feeds(hub: &Hub, page_hub: &Hub) -> Router {
    hub.router("/shell-feed")
        .merge(page_hub.router("/page-feed"))
        .merge(Hub::new().router("/outside"))
        .route(
            "/new.css",
            get(|| async { ([(header::CONTENT_TYPE, "text/css")], "") }),
        )
        .route("/notes", get(|| async { "plain text" }))
        .route("/nothing", get(|| async { StatusCode::NO_CONTENT }))
        .route("/favicon.ico", get(|| async { StatusCode::NO_CONTENT }))
}

/// The server, with the routes that are not pages of weave.
pub async fn serve(site: Site, sessions: bool) -> (TestServer, Hub, Hub) {
    let base = site.base;
    let (hub, page_hub) = (Hub::new(), Hub::new());
    let mut app = site.app();
    if sessions {
        app = app.sessions(sessions_of());
    }
    let feeds = feeds(&hub, &page_hub);
    let router: Router = match base {
        Base::Root => app.merge(feeds).into_router(),
        // The browser asks for the icon of the site, not of the app.
        Base::Nested => app
            .merge(feeds)
            .into_router()
            .route("/favicon.ico", get(|| async { StatusCode::NO_CONTENT })),
        Base::Stripped => Router::new()
            .nest("/team", app.merge(feeds).into_router())
            .route("/favicon.ico", get(|| async { StatusCode::NO_CONTENT })),
    };
    let router = router.layer(from_fn_with_state(site.switches.clone(), alter));
    (TestServer::start(router).await, hub, page_hub)
}

/// The browser on `path`, when the island of the shell is ready.
pub fn site(base: Base) -> Site {
    Site {
        base,
        switches: Switches::default(),
        open_policy: false,
        aside: false,
        quiet: false,
        plain_forms: false,
    }
}

pub async fn open_at(base: Base, path: &str) -> Run {
    open_with(site(base), path, false).await
}

pub async fn open_with(site: Site, path: &str, sessions: bool) -> Run {
    let (server, hub, page_hub) = serve(site.clone(), sessions).await;
    let page = Page::open().await;
    page.goto(&server.url(&site.url(path))).await;
    let run = Run {
        server,
        page,
        hub,
        page_hub,
        site,
    };
    ready(&run.page).await;
    run
}

pub async fn open(path: &str) -> Run {
    open_at(Base::Root, path).await
}

pub async fn ready(page: &Page) {
    island_ready(page, "lab").await;
    state(page, "Open").await;
}

/// Waits for the `<h1>` of the region.
pub async fn heading(page: &Page, text: &str) {
    page.wait_for(
        &format!("the heading {text}"),
        &format!("document.querySelector('main h1')?.textContent === '{text}'"),
    )
    .await;
}

/// The page was not loaded again since [`Page::mark_window`].
pub async fn same_document(page: &Page) {
    page.ensure(page.window_is_marked().await, "no whole page load")
        .await;
}

pub async fn loaded_again(page: &Page) {
    page.wait_for(
        "a whole page load",
        "!window.__weaveMark && document.readyState === 'complete'",
    )
    .await;
}

pub async fn address(page: &Page, run: &Run, path: &str) {
    page.wait_for(
        &format!("the address {path}"),
        &format!("location.href === '{}'", run.url(path)),
    )
    .await;
}

/// The requests of a kind `Document`.
pub fn documents(page: &Page) -> usize {
    page.requests()
        .iter()
        .filter(|request| request.kind == "Document")
        .count()
}

/// The requests to a path that are not a page load.
pub fn fetches(page: &Page, url: &str) -> usize {
    page.requests()
        .iter()
        .filter(|request| request.kind != "Document" && request.url == url)
        .count()
}

/// Waits a moment, so that a request or a change that should not be there can
/// show.
pub async fn settle(page: &Page) {
    page.eval("new Promise(done => setTimeout(done, 300))")
        .await;
}

/// Records the events of the swaps.
pub const WATCH: &str = "window.swaps = []; for (const name of ['weave:before-swap', 'weave:after-swap']) \
     document.addEventListener(name, e => swaps.push([name, location.pathname, document.title, \
     e.target.querySelector('h1')?.textContent]))";

async fn click_between_routes(base: Base) {
    let run = open_at(base, "/").await;
    let page = &run.page;
    let documents_before = documents(page);
    page.mark_window().await;
    page.eval(WATCH).await;
    page.click("#to-reports").await;
    heading(page, "Reports").await;
    address(page, &run, "/reports").await;
    page.expect(
        "the title and the metadata",
        &format!(
            "document.title === 'Reports' \
             && document.querySelectorAll('meta[name=description]').length === 1 \
             && document.querySelector('meta[name=description]').content === 'Reports' \
             && document.querySelectorAll('link[rel=canonical]').length === 1 \
             && document.querySelector('link[rel=canonical]').getAttribute('href') === '{}'",
            run.site.url("/reports")
        ),
    )
    .await;
    page.expect(
        "aria-current of the menu",
        "document.getElementById('to-reports').getAttribute('aria-current') === 'page' \
         && !document.getElementById('to-home').hasAttribute('aria-current')",
    )
    .await;
    page.wait_for(
        "the style of the component",
        "getComputedStyle(document.getElementById('styled')).color === 'rgb(0, 128, 0)' \
         || document.adoptedStyleSheets.length > 0",
    )
    .await;
    // The islands see the new address and the new title when they start.
    page.expect(
        "the order",
        &format!(
            "JSON.stringify(swaps) === JSON.stringify([\
             ['weave:before-swap','{0}','Reports','Home'],\
             ['weave:after-swap','{0}','Reports','Reports']])",
            run.site.url("/reports")
        ),
    )
    .await;
    island_ready(page, "lab").await;
    state(page, "Open").await;
    page.wait_for(
        "the new island is hydrated",
        "document.querySelector('#status #text')?.textContent === 'Open'",
    )
    .await;
    same_document(page).await;
    page.ensure(documents(page) == documents_before, "no new page load")
        .await;

    page.click("#home").await;
    heading(page, "Home").await;
    address(page, &run, "/").await;
    same_document(page).await;
    clean(page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_click_swaps_the_region_and_what_belongs_to_it() {
    click_between_routes(Base::Root).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_click_swaps_the_region_under_a_base_path() {
    click_between_routes(Base::Stripped).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_click_swaps_the_region_under_a_nested_base_path() {
    click_between_routes(Base::Nested).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_island_of_the_shell_goes_on_and_the_one_of_the_region_ends() {
    let run = open("/").await;
    let page = &run.page;
    let shell = run.hub.nth(0).await;
    shell.send("data: one\n\n");
    super::log(page, "message id= data=\"one\";").await;
    page.eval("window.kept = document.getElementById('lab')")
        .await;

    page.click("#to-reports").await;
    heading(page, "Reports").await;
    let feed = run.page_hub.nth(0).await;
    page.wait_for(
        "the island of the region",
        "document.querySelector('#status #text')?.textContent === 'Open'",
    )
    .await;
    page.click("#to-home").await;
    heading(page, "Home").await;
    // `on_cleanup` of the island of the region ran: its stream is closed.
    feed.closed().await;
    page.click("#to-reports").await;
    heading(page, "Reports").await;
    run.page_hub.nth(1).await;

    shell.send("data: two\n\n");
    super::log(page, "message id= data=\"one\";message id= data=\"two\";").await;
    page.expect(
        "the same island",
        "window.kept === document.getElementById('lab')",
    )
    .await;
    page.ensure(run.hub.count() == 1, "one connection of the shell")
        .await;
    assert!(!shell.is_closed());
    clean(page, &[]).await;
}

/// The scroll positions of the window and of the element around the region.
const POSITIONS: &str = "[scrollY, document.getElementById('scroller').scrollTop]";

pub async fn scroll_to(page: &Page, window: u32, inner: u32) {
    page.eval(&format!(
        "scrollTo(0, {window}); document.getElementById('scroller').scrollTop = {inner}"
    ))
    .await;
    positions(page, window, inner).await;
}

pub async fn positions(page: &Page, window: u32, inner: u32) {
    page.wait_for(
        &format!("the positions {window} and {inner}"),
        &format!("JSON.stringify({POSITIONS}) === '[{window},{inner}]'"),
    )
    .await;
}

/// A click that does not scroll to the link first.
pub async fn follow(page: &Page, id: &str) {
    page.eval(&format!("document.getElementById('{id}').click()"))
        .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn back_and_forward_show_the_page_the_address_and_the_positions() {
    let run = open("/").await;
    let page = &run.page;
    page.mark_window().await;
    scroll_to(page, 300, 700).await;
    follow(page, "next").await;
    heading(page, "Reports").await;
    // A click starts at the top.
    positions(page, 0, 0).await;
    scroll_to(page, 100, 200).await;

    page.eval("history.back()").await;
    heading(page, "Home").await;
    address(page, &run, "/").await;
    positions(page, 300, 700).await;
    page.eval("history.forward()").await;
    heading(page, "Reports").await;
    address(page, &run, "/reports").await;
    positions(page, 100, 200).await;
    same_document(page).await;

    // After a reload, the positions are still there.
    page.reload().await;
    ready(page).await;
    positions(page, 100, 200).await;
    page.eval("history.back()").await;
    heading(page, "Home").await;
    positions(page, 300, 700).await;
    page.eval("history.forward()").await;
    heading(page, "Reports").await;
    positions(page, 100, 200).await;
    clean(page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_click_with_a_fragment_starts_at_its_element() {
    let run = open("/").await;
    let page = &run.page;
    page.mark_window().await;
    follow(page, "there").await;
    heading(page, "Reports").await;
    address(page, &run, "/reports#end").await;
    page.wait_for(
        "the element at the top",
        "Math.abs(document.getElementById('end').getBoundingClientRect().top \
         - Math.max(0, document.getElementById('scroller').getBoundingClientRect().top)) < 40",
    )
    .await;
    same_document(page).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn back_to_a_fragment_of_another_region_loads_it_and_inside_one_region_loads_nothing() {
    let run = open("/doc").await;
    let page = &run.page;
    let doc = run.url("/doc");
    let reports = run.url("/reports");
    page.mark_window().await;
    page.click("#part").await;
    address(page, &run, "/doc#end").await;
    // Back inside one region.
    page.eval("history.back()").await;
    address(page, &run, "/doc").await;
    settle(page).await;
    page.ensure(fetches(page, &doc) == 0, "nothing was loaded")
        .await;
    page.eval("history.forward()").await;
    address(page, &run, "/doc#end").await;
    // An entry of an island that keeps the mark.
    page.eval("history.pushState({...history.state, tab: 2}, '', '?tab=2')")
        .await;
    page.eval("history.back()").await;
    address(page, &run, "/doc#end").await;
    settle(page).await;
    page.ensure(fetches(page, &doc) == 0, "nothing was loaded")
        .await;

    follow(page, "out").await;
    heading(page, "Reports").await;
    page.eval("history.back()").await;
    heading(page, "Doc").await;
    address(page, &run, "/doc#end").await;
    page.ensure(fetches(page, &doc) == 1, "the region of the fragment")
        .await;
    page.ensure(fetches(page, &reports) == 1, "one click").await;
    same_document(page).await;
    clean(page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn an_entry_of_an_island_with_another_query_and_no_mark_loads_the_region() {
    let run = open("/doc").await;
    let page = &run.page;
    page.mark_window().await;
    page.eval("history.pushState(null, '', '?x=1'); history.pushState(null, '', '?y=1')")
        .await;
    page.eval("history.back()").await;
    // The page load of `/doc` was the first request for it.
    page.wait_for_requests("/doc", 2).await;
    address(page, &run, "/doc?x=1").await;
    page.ensure(fetches(page, &run.url("/doc?x=1")) == 1, "the region")
        .await;
    same_document(page).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_link_to_the_page_that_is_shown_loads_it_again_without_an_entry() {
    let run = open("/doc").await;
    let page = &run.page;
    page.mark_window().await;
    let length = page.eval("history.length").await;
    page.eval("document.querySelector('h1').dataset.old = 1")
        .await;
    follow(page, "self").await;
    page.wait_for("a new region", "!document.querySelector('h1[data-old]')")
        .await;
    page.ensure(page.eval("history.length").await == length, "no entry")
        .await;
    same_document(page).await;
}

/// The built-in 404 page.
pub async fn not_found(page: &Page) {
    page.wait_for(
        "the 404 page",
        "document.querySelector('h1')?.textContent === '404 Not found'",
    )
    .await;
}

/// Back to `/doc` after it was deleted. `history` of the test has the entry
/// before it, then `/doc`, then `/reports`.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn back_to_a_deleted_page_shows_the_404_page_and_forward_the_right_one() {
    let run = open("/").await;
    let page = &run.page;
    page.click("#to-doc").await;
    heading(page, "Doc").await;
    page.click("#to-reports").await;
    heading(page, "Reports").await;
    run.site.switches.gone.store(true, Ordering::SeqCst);
    page.eval("history.back()").await;
    page.wait_for(
        "the 404 page",
        "document.querySelector('h1')?.textContent === '404 Not found'",
    )
    .await;
    address(page, &run, "/doc").await;
    page.eval("history.forward()").await;
    heading(page, "Reports").await;
    address(page, &run, "/reports").await;
    page.eval("history.back()").await;
    page.wait_for(
        "the 404 page",
        "document.querySelector('h1')?.textContent === '404 Not found'",
    )
    .await;
    page.eval("history.back()").await;
    heading(page, "Home").await;
    address(page, &run, "/").await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_same_holds_when_the_two_addresses_differ_only_in_the_fragment() {
    let run = deleted_behind_a_fragment().await;
    let page = &run.page;
    page.mark_window().await;
    page.eval("history.forward()").await;
    loaded_again(page).await;
    address(page, &run, "/doc").await;
    not_found(page).await;

    // From the 404 page, one more Back shows the page before it.
    let run = deleted_behind_a_fragment().await;
    let page = &run.page;
    page.eval("history.back()").await;
    heading(page, "Home").await;
    address(page, &run, "/").await;
}

/// Two entries whose addresses differ only in the fragment, each with a region
/// of its own, and Back to the first one after the page was deleted.
async fn deleted_behind_a_fragment() -> Run {
    let run = open("/").await;
    let page = &run.page;
    go(page, "/doc#end").await;
    heading(page, "Doc").await;
    follow(page, "self").await;
    address(page, &run, "/doc").await;
    run.site.switches.gone.store(true, Ordering::SeqCst);
    page.eval("history.back()").await;
    not_found(page).await;
    address(page, &run, "/doc#end").await;
    run
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn back_two_times_before_the_page_is_there_shows_the_first_one() {
    let run = open("/").await;
    let page = &run.page;
    page.click("#to-doc").await;
    heading(page, "Doc").await;
    page.click("#to-reports").await;
    heading(page, "Reports").await;
    // The answer for `/doc` does not fit now, and its page load hangs.
    run.site.switches.deployed.store(true, Ordering::SeqCst);
    run.site.switches.hang.store(true, Ordering::SeqCst);
    page.eval("history.back(); setTimeout(() => history.back(), 1000)")
        .await;
    // The click, the request of Back and the page load of it.
    page.wait_for_requests("/doc", 3).await;
    tokio::time::sleep(Duration::from_millis(1500)).await;
    heading(page, "Home").await;
    address(page, &run, "/").await;
    run.site.switches.open.notify_one();
}

#[derive(Serialize, Deserialize)]
struct User {
    name: String,
}

fn sessions_of() -> Sessions {
    let key = SigningKey::from_base64("AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=");
    Sessions::new(key.expect("a key")).not_secure()
}

/// Puts a link into the region and clicks it.
pub async fn go(page: &Page, href: &str) {
    page.eval(&format!(
        "(()=>{{const a=document.createElement('a');a.href='{href}';a.textContent='go';\
         document.querySelector('main').append(a);a.click()}})()"
    ))
    .await;
}
