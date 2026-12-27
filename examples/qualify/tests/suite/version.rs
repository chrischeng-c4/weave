//! `/version`: `new_version`, with the test clock as a script of the page.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use axum::Router;
use axum::extract::Request;
use tower::ServiceExt as _;
use weave_browser_test::{CLOCK, Page, TestServer};

use crate::common::{self, text};
use crate::serve;

const PATH: &str = "/_weave/version.txt";

/// The timers of the watcher. The time limit of a question, which is 10
/// seconds, does not count.
const TIMERS: &str = "window.__clock.delays().filter(delay => delay !== 10000).length";

/// The app with version 1, and after `newer` is set with version 2, as after a
/// new deployment.
fn two_versions(newer: Arc<AtomicBool>) -> Router {
    let first = common::app("1", Some(CLOCK)).into_router();
    let second = common::app("2", Some(CLOCK)).into_router();
    Router::new().fallback(move |request: Request| {
        let app = if newer.load(Ordering::SeqCst) {
            second.clone()
        } else {
            first.clone()
        };
        async move {
            let Ok(response) = app.oneshot(request).await;
            response
        }
    })
}

/// The watcher has one timer: no question is on its way.
async fn waiting(page: &Page) {
    page.wait_for("the timer of the watcher", &format!("{TIMERS} === 1"))
        .await;
}

async fn question(server: &TestServer, page: &Page, ms: u64, count: usize) {
    page.eval(&format!("window.__clock.advance({ms})")).await;
    server.wait_for_received(PATH, count).await;
    waiting(page).await;
}

/// Matrix: `new_version`. The timer asks, and the signal is true after three
/// equal answers. "Reload" then shows the new version.
#[tokio::test]
#[ignore = "needs any browser"]
async fn three_equal_answers_show_the_new_version() {
    let newer = Arc::new(AtomicBool::new(false));
    let (server, page) = serve(two_versions(Arc::clone(&newer))).await;
    page.goto(&server.url("/version")).await;
    page.wait_for("the clock and the watcher", "!!window.__clock")
        .await;
    waiting(&page).await;
    text(&page, "version", "1").await;
    newer.store(true, Ordering::SeqCst);
    question(&server, &page, 5 * 60_000, 1).await;
    question(&server, &page, 30_000, 2).await;
    page.expect("not yet", "!document.getElementById('new')")
        .await;
    page.eval("window.__clock.advance(30000)").await;
    server.wait_for_received(PATH, 3).await;
    text(&page, "new", "A new version is there").await;
    page.click("#reload").await;
    text(&page, "version", "2").await;
    waiting(&page).await;
    page.expect("no text", "!document.getElementById('new')")
        .await;
}
