//! `new_version` in a headless Chromium (ADR 0026).
//!
//! A script replaces the clock and the long timers of the page, so no test
//! waits for minutes. The requests, the DOM and the back/forward cache are
//! real. The test decides what `/_weave/version.txt` answers.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::extract::Request;
use axum::http::{StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::get;
use events::islands::newer::{Newer, NewerProps};
use weave::{App, Csp, PageResult, Security, Version, View, view};
use weave_browser_test::{CLOCK, Page, TestServer};

use crate::{clean, document, pkg_dir};

const SECOND: u64 = 1000;
const MINUTE: u64 = 60 * SECOND;

/// The timers of the watcher. The time limit of a question, which is 10
/// seconds, does not count.
const TIMERS: &str = "window.__clock.delays().filter(d => d !== 10000).length";

/// What the route of the version answers.
#[derive(Clone, Copy)]
enum Says {
    /// What the app answers.
    App,
    /// A version, as the app would write it.
    Version(&'static str),
    /// A status, a type and a body.
    Raw(StatusCode, &'static str, &'static str),
    /// A redirect to a plain text with another version.
    Redirect,
    /// A connection that breaks.
    Broken,
    /// No answer at all.
    Hang,
}

#[derive(Clone)]
struct Route {
    says: Arc<Mutex<Says>>,
    asked: Arc<Mutex<usize>>,
}

impl Route {
    fn new() -> Self {
        Self {
            says: Arc::new(Mutex::new(Says::App)),
            asked: Arc::new(Mutex::new(0)),
        }
    }

    fn say(&self, says: Says) {
        *self.says.lock().expect("not poisoned") = says;
    }

    fn asked(&self) -> usize {
        *self.asked.lock().expect("not poisoned")
    }

    fn wrap(&self, router: Router) -> Router {
        let route = self.clone();
        router
            .route("/elsewhere", get(|| async { "v2" }))
            .layer(middleware::from_fn(move |request: Request, next: Next| {
                let route = route.clone();
                async move { route.answer(request, next).await }
            }))
    }

    async fn answer(&self, request: Request, next: Next) -> Response {
        if !request.uri().path().ends_with("/_weave/version.txt") {
            return next.run(request).await;
        }
        *self.asked.lock().expect("not poisoned") += 1;
        let says = *self.says.lock().expect("not poisoned");
        let plain = "text/plain; charset=utf-8";
        match says {
            Says::App => next.run(request).await,
            Says::Version(text) => ([(header::CONTENT_TYPE, plain)], text).into_response(),
            Says::Raw(status, kind, body) => {
                (status, [(header::CONTENT_TYPE, kind)], body).into_response()
            }
            Says::Hang => std::future::pending().await,
            Says::Redirect => {
                (StatusCode::FOUND, [(header::LOCATION, "/elsewhere")]).into_response()
            }
            Says::Broken => {
                // A part of the body arrives first: a browser asks again by
                // itself when a connection breaks before the answer.
                let broken = futures_util::stream::unfold(0, |part| async move {
                    match part {
                        0 => Some((Ok("v"), 1)),
                        1 => {
                            tokio::time::sleep(Duration::from_millis(50)).await;
                            Some((Err(std::io::Error::other("broken")), 2))
                        }
                        _ => None,
                    }
                });
                ([(header::CONTENT_TYPE, plain)], Body::from_stream(broken)).into_response()
            }
        }
    }
}

fn two_islands() -> View {
    view! {
        <form method="post"><button id="send">"Send"</button></form>
        <Newer id="one".to_owned()/>
        <Newer id="two".to_owned()/>
    }
}

fn app() -> App {
    events::app()
        .package_dir(pkg_dir())
        .security(Security::new().csp(Csp::new()))
        .version(Version::new("v1"))
        .route("/v", |_| async { document(two_islands()) })
        .action("/v", |_| async {
            PageResult::from(document(two_islands())).status(422)
        })
        .route("/other", |_| async { document(view! { <p>"Other"</p> }) })
}

async fn open_clock(router: Router, path: &str) -> (TestServer, Page) {
    let router = router.route("/favicon.ico", get(|| async { StatusCode::NO_CONTENT }));
    let server = TestServer::start(router).await;
    let page = Page::open().await;
    page.run_before_load(CLOCK).await;
    page.goto(&server.url(path)).await;
    (server, page)
}

/// The page of [`app`], when the watcher waits for its first question.
async fn start() -> (TestServer, Page, Route) {
    let route = Route::new();
    let (server, page) = open_clock(route.wrap(app().into_router()), "/v").await;
    waiting(&page).await;
    page.mark_window().await;
    (server, page, route)
}

/// The watcher has one timer: no question is on its way.
async fn waiting(page: &Page) {
    page.wait_for("the timer of the watcher", &format!("{TIMERS} === 1"))
        .await;
}

async fn advance(page: &Page, ms: u64) {
    page.eval(&format!("window.__clock.advance({ms})")).await;
}

async fn visibility(page: &Page, state: &str) {
    page.eval(&format!("window.__clock.visibility('{state}')"))
        .await;
}

/// Moves the clock to the next question and waits for its answer. `count` is
/// how many questions there are then.
async fn question(page: &Page, route: &Route, ms: u64, count: usize) {
    advance(page, ms).await;
    asked(page, route, count).await;
    waiting(page).await;
}

async fn asked(page: &Page, route: &Route, count: usize) {
    let end = tokio::time::Instant::now() + page.timeout;
    while route.asked() < count {
        page.ensure(
            tokio::time::Instant::now() < end,
            &format!("question {count}"),
        )
        .await;
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    page.ensure(route.asked() == count, &format!("only {count} questions"))
        .await;
}

async fn shows(page: &Page, id: &str, text: &str) {
    page.wait_for(
        &format!("`{text}` in #{id}"),
        &format!("document.getElementById('{id}')?.textContent === '{text}'"),
    )
    .await;
}

/// Three answers with `v2`, from a watcher that waits five minutes. `count` is
/// how many questions there were.
async fn three(page: &Page, route: &Route, count: usize) {
    route.say(Says::Version("v2"));
    question(page, route, 5 * MINUTE, count + 1).await;
    question(page, route, 30 * SECOND, count + 2).await;
    shows(page, "one", "same").await;
    advance(page, 30 * SECOND).await;
    asked(page, route, count + 3).await;
    shows(page, "one", "new").await;
}

/// The page asks no more, whatever time passes.
async fn silent(page: &Page, route: &Route) {
    let count = route.asked();
    page.expect("no timer", &format!("{TIMERS} === 0")).await;
    advance(page, 60 * MINUTE).await;
    visibility(page, "hidden").await;
    visibility(page, "visible").await;
    // A request would be there now: one to the same server is done after it.
    page.eval("fetch('/elsewhere').then(r => r.text())").await;
    page.ensure(route.asked() == count, "no question").await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn three_answers_show_the_new_version_in_each_island_without_a_reload() {
    let (_server, page, route) = start().await;
    // The answer of the app itself is the version of the page.
    question(&page, &route, 5 * MINUTE, 1).await;
    shows(&page, "one", "same").await;
    advance(&page, 5 * MINUTE - 1).await;
    page.ensure(route.asked() == 1, "not before five minutes")
        .await;
    route.say(Says::Version("v2"));
    question(&page, &route, 1, 2).await;
    question(&page, &route, 30 * SECOND, 3).await;
    shows(&page, "one", "same").await;
    advance(&page, 30 * SECOND).await;
    asked(&page, &route, 4).await;
    shows(&page, "one", "new").await;
    shows(&page, "two", "new").await;
    silent(&page, &route).await;
    page.ensure(page.window_is_marked().await, "weave never reloads")
        .await;
    clean(&page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_redirect_an_error_page_and_a_broken_connection_are_not_a_new_version() {
    let (_server, page, route) = start().await;
    let plain = "text/plain";
    let answers = [
        Says::Redirect,
        Says::Raw(StatusCode::INTERNAL_SERVER_ERROR, plain, "v2"),
        Says::Raw(StatusCode::NOT_FOUND, plain, "v2"),
        Says::Raw(StatusCode::OK, "text/html", "v2"),
        Says::Raw(StatusCode::OK, plain, "<html>Sign in</html>"),
        Says::Raw(StatusCode::OK, plain, ""),
        Says::Broken,
    ];
    let mut count = 0;
    for says in answers {
        route.say(says);
        for _ in 0..3 {
            count += 1;
            question(&page, &route, 5 * MINUTE, count).await;
        }
        shows(&page, "one", "same").await;
    }
    // Good answers still count after all of these.
    three(&page, &route, count).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_hidden_page_does_not_ask_and_asks_when_it_shows_again() {
    let (_server, page, route) = start().await;
    visibility(&page, "hidden").await;
    advance(&page, 60 * MINUTE).await;
    page.eval("fetch('/elsewhere').then(r => r.text())").await;
    page.ensure(route.asked() == 0, "no question while hidden")
        .await;
    visibility(&page, "visible").await;
    asked(&page, &route, 1).await;
    waiting(&page).await;
    // Less than a minute after a question, showing the page asks nothing.
    advance(&page, 30 * SECOND).await;
    visibility(&page, "hidden").await;
    visibility(&page, "visible").await;
    waiting(&page).await;
    page.ensure(route.asked() == 1, "one question").await;
    visibility(&page, "hidden").await;
    advance(&page, 30 * SECOND).await;
    visibility(&page, "visible").await;
    asked(&page, &route, 2).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_page_from_the_back_forward_cache_asks_again() {
    let (server, page, route) = start().await;
    page.eval("window.__clock.sleep(120000)").await;
    page.goto(&server.url("/other")).await;
    page.ensure(route.asked() == 0, "no question while away")
        .await;
    page.eval("history.back()").await;
    page.wait_for(
        "the page of the cache",
        "location.pathname === '/v' && window.__weaveMark === true",
    )
    .await;
    asked(&page, &route, 1).await;
    waiting(&page).await;
    clean(&page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_watcher_ends_with_the_last_island_and_starts_again() {
    let (_server, page, route) = start().await;
    question(&page, &route, 5 * MINUTE, 1).await;
    page.click("#one-toggle").await;
    // One island still uses it.
    question(&page, &route, 5 * MINUTE, 2).await;
    page.click("#two-toggle").await;
    page.wait_for("no timer", &format!("{TIMERS} === 0")).await;
    silent(&page, &route).await;
    let count = route.asked();
    page.click("#one-toggle").await;
    // The last question is old, so it asks at once.
    asked(&page, &route, count + 1).await;
    waiting(&page).await;
    shows(&page, "one", "same").await;
    clean(&page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn an_island_of_a_form_answer_shows_what_the_page_knows() {
    let (_server, page, route) = start().await;
    // Before the answer is known, a swap does not add a second watcher.
    page.click("#send").await;
    page.wait_for_posts(1).await;
    waiting(&page).await;
    question(&page, &route, 5 * MINUTE, 1).await;
    three(&page, &route, 1).await;
    page.eval("window.__old = document.getElementById('one')")
        .await;
    page.click("#send").await;
    page.wait_for(
        "the new island",
        "document.getElementById('one') !== window.__old",
    )
    .await;
    shows(&page, "one", "new").await;
    shows(&page, "two", "new").await;
    silent(&page, &route).await;
    page.ensure(page.window_is_marked().await, "weave never reloads")
        .await;
    // Chromium writes its own line about the status 422.
    clean(&page, &["Failed to load resource"]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_question_has_the_base_path() {
    let route = Route::new();
    let router = route.wrap(app().base_path_nested("/base").into_router());
    let (_server, page) = open_clock(router, "/base/v").await;
    waiting(&page).await;
    question(&page, &route, 5 * MINUTE, 1).await;
    page.ensure(
        page.requests()
            .iter()
            .any(|request| request.url.ends_with("/base/_weave/version.txt")),
        "the base path",
    )
    .await;
    shows(&page, "one", "same").await;
    three(&page, &route, 1).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_page_without_a_version_never_asks() {
    let route = Route::new();
    let app = events::app()
        .package_dir(pkg_dir())
        .route("/v", |_| async { document(two_islands()) });
    let (_server, page) = open_clock(route.wrap(app.into_router()), "/v").await;
    shows(&page, "one", "same").await;
    crate::island_ready(&page, "one-toggle").await;
    page.click("#one-toggle").await;
    page.wait_for("the island works", "!document.getElementById('one')")
        .await;
    page.expect("no timer", &format!("{TIMERS} === 0")).await;
    silent(&page, &route).await;
}

/// A folder of one test. It is removed at the end.
struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn copy(from: &Path, to: &Path) {
    fs::create_dir_all(to).expect("a folder");
    for entry in fs::read_dir(from).expect("a folder") {
        let entry = entry.expect("an entry");
        let target = to.join(entry.file_name());
        if entry.file_type().expect("a type").is_dir() {
            copy(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).expect("a copy");
        }
    }
}

/// The files of `dir`, as a static host sends them: the type by the extension.
fn static_host(dir: PathBuf) -> Router {
    Router::new().fallback(move |request: Request| {
        let dir = dir.clone();
        async move {
            let path = request.uri().path().trim_start_matches('/').to_owned();
            let mut file = dir.join(&path);
            if file.is_dir() {
                file = file.join("index.html");
            }
            let kind = match file.extension().and_then(|extension| extension.to_str()) {
                Some("html") => "text/html; charset=utf-8",
                Some("js") => "text/javascript",
                Some("wasm") => "application/wasm",
                Some("txt") => "text/plain",
                _ => "application/octet-stream",
            };
            match fs::read(file) {
                Ok(bytes) => ([(header::CONTENT_TYPE, kind)], bytes).into_response(),
                Err(_) => (StatusCode::NOT_FOUND, Html("")).into_response(),
            }
        }
    })
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_static_export_shows_a_new_version_of_its_file() {
    let temp = Folder(std::env::temp_dir().join(format!("weave-version-{}", std::process::id())));
    let _ = fs::remove_dir_all(&temp.0);
    let hash = "0123456789abcdef";
    copy(&pkg_dir(), &temp.0.join("pkg").join(hash));
    fs::write(
        temp.0.join("pkg/weave-manifest.json"),
        format!("{{\"version\":1,\"package\":\"events\",\"hash\":\"{hash}\"}}"),
    )
    .expect("the manifest");
    fs::create_dir(temp.0.join("public")).expect("public");
    let out = temp.0.join("out");
    events::app()
        .package_dir(temp.0.join("pkg"))
        .public_dir(temp.0.join("public"))
        .version(Version::new("v1"))
        .route("/v", |_| async { document(two_islands()) })
        .export(&out)
        .await
        .expect("the export");

    let route = Route::new();
    let (_server, page) = open_clock(route.wrap(static_host(out.clone())), "/v").await;
    waiting(&page).await;
    question(&page, &route, 5 * MINUTE, 1).await;
    shows(&page, "one", "same").await;
    // A new deployment replaces the file.
    fs::write(out.join("_weave/version.txt"), "v2").expect("the version");
    question(&page, &route, 5 * MINUTE, 2).await;
    question(&page, &route, 30 * SECOND, 3).await;
    advance(&page, 30 * SECOND).await;
    asked(&page, &route, 4).await;
    shows(&page, "one", "new").await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_question_without_an_answer_ends_after_10_seconds() {
    let (_server, page, route) = start().await;
    route.say(Says::Hang);
    advance(&page, 5 * MINUTE).await;
    asked(&page, &route, 1).await;
    page.expect("no next question yet", &format!("{TIMERS} === 0"))
        .await;
    advance(&page, 10 * SECOND).await;
    waiting(&page).await;
    three(&page, &route, 1).await;
}

/// `AbortSignal.timeout` came with Chrome 103 (complete with 124), Firefox 100
/// and Safari 16. A browser without it must not lose the islands of the page.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_browser_without_abort_signal_timeout_works_the_same() {
    let route = Route::new();
    let router = route.wrap(app().into_router());
    let router = router.route("/favicon.ico", get(|| async { StatusCode::NO_CONTENT }));
    let server = TestServer::start(router).await;
    let page = Page::open().await;
    page.run_before_load(CLOCK).await;
    page.run_before_load("delete AbortSignal.timeout;").await;
    page.goto(&server.url("/v")).await;
    waiting(&page).await;
    three(&page, &route, 0).await;
    // The other islands of the page still work.
    page.click("#two-toggle").await;
    page.wait_for("the part is gone", "!document.getElementById('two')")
        .await;
    clean(&page, &[]).await;
}

/// Chromium also sends `visibilitychange` when a page comes back from the
/// cache. This test sends `pageshow` alone, for a browser that does not.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn pageshow_of_a_kept_page_alone_asks_again() {
    let (_server, page, route) = start().await;
    page.eval("window.__clock.sleep(120000)").await;
    page.eval("dispatchEvent(new PageTransitionEvent('pageshow', { persisted: false }))")
        .await;
    page.expect("the timer stays", &format!("{TIMERS} === 1"))
        .await;
    page.ensure(route.asked() == 0, "a new page is not asked for")
        .await;
    page.eval("dispatchEvent(new PageTransitionEvent('pageshow', { persisted: true }))")
        .await;
    asked(&page, &route, 1).await;
}
