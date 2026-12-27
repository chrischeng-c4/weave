//! `/list`: the counter of step M4. It counts an Enter outside a composition of
//! an input method, and no other. A driver of Safari has no composition, so this
//! test is not in the suite.

#[path = "common/app.rs"]
mod common;

use common::text;
use weave_browser_test::{Page, TestServer};

const ROW: &str = "#rows > li[data-id=\"3\"] input";

/// A key that no driver can send as a real one: what a browser would give the
/// page with these values.
async fn key(page: &Page, composing: bool, code: u32) {
    page.eval(&format!(
        "document.activeElement.dispatchEvent(new KeyboardEvent('keydown', \
         {{key: 'Enter', bubbles: true, isComposing: {composing}, keyCode: {code}}})); null"
    ))
    .await;
}

async fn count(page: &Page, count: u32) {
    text(page, "enters", &count.to_string()).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn only_an_enter_outside_a_composition_counts() {
    let server = TestServer::start(common::app("1", None).into_router()).await;
    let mut page = Page::open().await;
    page.timeout = std::time::Duration::from_secs(30);
    page.goto(&server.url("/list")).await;
    text(&page, "status", "ready").await;
    // The list stays for almost 2 seconds after it changed.
    let order = "[...document.querySelectorAll('#rows > li')].map(li => li.dataset.id).join()";
    let before = page.eval(order).await.as_str().expect("a text").to_owned();
    page.wait_for("another order", &format!("{order} !== '{before}'"))
        .await;
    page.click(ROW).await;
    count(&page, 0).await;
    // What each Enter was, so that a test of "not counted" sees that it came.
    page.eval(
        "window.keys = []; document.addEventListener('keydown', event => { \
         if (event.key === 'Enter') window.keys.push(event.isComposing) }); null",
    )
    .await;
    page.press("Enter").await;
    count(&page, 1).await;
    // Another key does not count.
    page.press("a").await;
    page.expect("the key came", "document.activeElement.value === 'a'")
        .await;
    count(&page, 1).await;

    page.compose("ㄋ").await;
    page.compose("你").await;
    // Chromium gives the page the Enter of a composition with `isComposing`
    // set. Firefox takes no key while a composition is open, so the event is
    // made by the test.
    if std::env::var("WEAVE_BROWSER").is_ok_and(|browser| browser == "firefox") {
        key(&page, true, 13).await;
    } else {
        page.press("Enter").await;
    }
    count(&page, 1).await;
    page.expect(
        "the Enter of the composition came",
        "window.keys.join() === 'false,true'",
    )
    .await;
    page.insert_text("你").await;

    // The old order of WebKit: the Enter that ends a composition comes after
    // `compositionend`, and only its `keyCode` 229 shows it.
    key(&page, false, 229).await;
    count(&page, 1).await;
    key(&page, true, 13).await;
    count(&page, 1).await;
    // The same event without the two marks counts, so the two before were
    // seen and left out.
    key(&page, false, 13).await;
    count(&page, 2).await;
}
