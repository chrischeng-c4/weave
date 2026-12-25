//! The demo pages of `examples/guide`, in a headless Chromium.

#[path = "../common/pkg.rs"]
mod pkg;
mod session;

use axum::extract::Request;
use axum::http::header::CONTENT_TYPE;
use axum::middleware::{self, Next};
use axum::response::IntoResponse;
use weave::Version;
use weave_browser_test::{CLOCK, Page, TestServer};

/// The watcher has one timer: the one of the next question. The time limit of a
/// question, which is 10 seconds, does not count.
const WAITS: &str = "window.__clock.delays().filter(d => d !== 10000).length === 1";

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_guide_shows_the_progress_of_a_job() {
    let app = guide::app()
        .package_dir(pkg::build("guide"))
        .security(guide::security::security())
        .merge(guide::progress::routes());
    let server = TestServer::start(app.into_router()).await;
    let page = Page::open().await;
    page.goto(&server.url("/progress")).await;
    let done = "document.getElementById('job-status')?.textContent === 'Done' \
                && document.getElementById('job-bar')?.value === 5";
    page.wait_for("the end of the job", done).await;
    page.click("#job-again").await;
    page.wait_for(
        "the job starts again",
        "document.getElementById('job-status')?.textContent !== 'Done'",
    )
    .await;
    page.wait_for("the end of the second job", done).await;
    page.ensure(page.violations().is_empty(), "no violation")
        .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_guide_offers_to_load_a_new_version() {
    let app = guide::app()
        .package_dir(pkg::build("guide"))
        .security(guide::security::security())
        .version(Version::new("v1"));
    // The server of the next deployment, for this one file.
    let router = app.into_router().layer(middleware::from_fn(
        |request: Request, next: Next| async move {
            if request.uri().path() == "/_weave/version.txt" {
                return ([(CONTENT_TYPE, "text/plain")], "v2").into_response();
            }
            next.run(request).await
        },
    ));
    let server = TestServer::start(router).await;
    let page = Page::open().await;
    page.run_before_load(CLOCK).await;
    page.goto(&server.url("/search")).await;
    for wait in [300_000, 30_000, 30_000] {
        page.wait_for("the timer of the watcher", WAITS).await;
        page.expect("no line yet", "!document.querySelector('#new-version p')")
            .await;
        page.eval(&format!("window.__clock.advance({wait})")).await;
    }
    page.wait_for("the line", "document.querySelector('#new-version a')")
        .await;
    page.mark_window().await;
    page.click("#new-version a").await;
    page.wait_for(
        "the page loads again",
        "!window.__weaveMark && document.readyState === 'complete'",
    )
    .await;
    page.ensure(page.violations().is_empty(), "no violation")
        .await;
}
