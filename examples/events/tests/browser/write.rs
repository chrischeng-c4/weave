//! `write_each` in a headless Chromium (ADR 0028), with the page clock of
//! `weave-browser-test`.

use events::islands::writes::{Writes, WritesProps};
use weave::{Csp, Security, view};
use weave_browser_test::{CLOCK, Page, TestServer};

use super::{clean, document, island_ready, pkg_dir};

async fn ready() -> (TestServer, Page) {
    let router = events::app()
        .package_dir(pkg_dir())
        .security(Security::new().csp(Csp::new()))
        .route("/write", |_| async { document(view! { <Writes/> }) })
        .into_router()
        .route(
            "/favicon.ico",
            axum::routing::get(|| async { axum::http::StatusCode::NO_CONTENT }),
        );
    let server = TestServer::start(router).await;
    let page = Page::open().await;
    page.run_before_load(CLOCK).await;
    page.goto(&server.url("/write")).await;
    island_ready(&page, "writes").await;
    (server, page)
}

async fn text_is(page: &Page, id: &str, text: &str) {
    page.wait_for(
        &format!("`{text}` in #{id}"),
        &format!("document.getElementById('{id}')?.textContent === '{text}'"),
    )
    .await;
}

/// Waits for exactly this number of timeouts of the page.
async fn delays(page: &Page, expected: usize) {
    page.wait_for(
        &format!("{expected} timeouts"),
        &format!("__clock.delays().length === {expected}"),
    )
    .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_card_that_leaves_the_list_does_not_stop_its_write() {
    let (_server, page) = ready().await;
    page.click("#run-1").await;
    page.click("#run-2").await;
    page.click("#run-1").await;
    text_is(&page, "state-1", "sending").await;
    text_is(&page, "state-2", "sending").await;
    page.click("#filter").await;
    page.wait_for("no card 1", "!document.getElementById('card-1')")
        .await;
    page.click("#fail").await;
    text_is(&page, "message", "card 1: refused;").await;
    text_is(&page, "state-2", "sending").await;
    page.click("#accept").await;
    text_is(&page, "message", "card 1: refused;card 2 is done;").await;
    text_is(&page, "state-2", "idle").await;
    // The second click on card 1 sent nothing.
    page.click("#accept").await;
    text_is(&page, "message", "card 1: refused;card 2 is done;").await;
    delays(&page, 0).await;
    clean(&page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_card_that_left_the_list_still_has_its_time_limit() {
    let (_server, page) = ready().await;
    page.click("#run-1").await;
    text_is(&page, "state-1", "sending").await;
    page.click("#filter").await;
    page.eval("__clock.advance(59999)").await;
    text_is(&page, "message", "").await;
    page.eval("__clock.advance(1)").await;
    text_is(&page, "message", "card 1: no answer;").await;
    delays(&page, 0).await;
    clean(&page, &[]).await;
}
