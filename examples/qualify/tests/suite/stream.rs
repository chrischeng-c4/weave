//! `/stream`: the event stream, "back" and the back/forward cache, and a new
//! connection after a cut.

use weave_browser_test::{Page, TestServer};

use crate::common::text;
use crate::{browser, open};

const TICKS: &str = "Number(document.getElementById('ticks').textContent)";

async fn ticks(page: &Page) -> u64 {
    page.eval(TICKS).await.as_u64().expect("a number")
}

/// Waits until the number went up by at least 2.
async fn goes_up(page: &Page) {
    let before = ticks(page).await;
    page.wait_for("the number goes up", &format!("{TICKS} >= {before} + 2"))
        .await;
}

async fn streaming() -> (TestServer, Page) {
    let (server, page) = open("/stream").await;
    page.wait_for("two events", &format!("{TICKS} >= 2")).await;
    (server, page)
}

/// Goes to the other page and back again with a real "back".
async fn away_and_back(page: &Page) {
    page.mark_window().await;
    page.click("#other").await;
    page.wait_for("the other page", "!!document.getElementById('other-page')")
        .await;
    page.eval("(history.back(), null)").await;
    page.wait_for(
        "the page of before",
        "location.pathname === '/stream' && document.readyState === 'complete' \
         && ['kept', 'loaded again'].includes(document.getElementById('how').textContent)",
    )
    .await;
}

/// Whether the page is the one of before. The text of the page says the same.
async fn kept(page: &Page) -> bool {
    let kept = page.window_is_marked().await;
    text(page, "how", if kept { "kept" } else { "loaded again" }).await;
    kept
}

/// Matrix: bfcache with `event_source`. With an open stream, Chromium keeps the
/// page, and Firefox loads it again. In both, the stream is open afterwards.
#[tokio::test]
#[ignore = "needs any browser"]
async fn back_with_an_open_stream_has_a_running_stream() {
    let (server, page) = streaming().await;
    away_and_back(&page).await;
    let kept = kept(&page).await;
    match browser().as_str() {
        "chromium" => assert!(kept, "Chromium keeps the page"),
        "firefox" => assert!(!kept, "Firefox loads the page again"),
        other => println!("{other} with an open stream: kept = {kept}"),
    }
    goes_up(&page).await;
    server.wait_for_received("/api/ticks", 2).await;
}

/// Matrix: bfcache with `event_source`. With a closed stream the page is kept,
/// and the stream stays closed.
#[tokio::test]
#[ignore = "needs any browser"]
async fn back_with_a_closed_stream_keeps_the_page() {
    let (server, page) = streaming().await;
    page.click("#stop").await;
    let at_stop = ticks(&page).await;
    away_and_back(&page).await;
    let kept = kept(&page).await;
    match browser().as_str() {
        "chromium" | "firefox" => assert!(kept, "{} keeps the page", browser()),
        other => println!("{other} with a closed stream: kept = {kept}"),
    }
    if !kept {
        // A page that loads again starts a stream of its own.
        goes_up(&page).await;
        return;
    }
    // A stream that opens again would have an event by now: the server sends
    // one at once.
    page.eval("(window.returned = performance.now(), null)")
        .await;
    page.wait_for("2 seconds", "performance.now() - window.returned > 2000")
        .await;
    page.expect("no new event", &format!("{TICKS} === {at_stop}"))
        .await;
    let streams = server.received().into_iter();
    assert_eq!(streams.filter(|sent| sent.path == "/api/ticks").count(), 1);
}

/// Matrix: reconnect of `event_source`. The server drops the stream, and the
/// browser asks again.
#[tokio::test]
#[ignore = "needs any browser"]
async fn a_cut_stream_connects_again_and_the_number_goes_on() {
    let (server, page) = streaming().await;
    let before = ticks(&page).await;
    page.mark_window().await;
    assert!(server.cut("/api/ticks") >= 1);
    server.wait_for_received("/api/ticks", 2).await;
    page.wait_for("new events", &format!("{TICKS} >= {before} + 2"))
        .await;
    page.ensure(page.window_is_marked().await, "still the same page")
        .await;
}
