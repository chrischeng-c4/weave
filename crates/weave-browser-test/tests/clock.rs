//! The page clock (ADR 0028, decision 41) in a headless browser.

use axum::Router;
use axum::response::Html;
use axum::routing::get;
use weave_browser_test::{CLOCK, Page, TestServer};

async fn open() -> (TestServer, Page) {
    let router = Router::new().route("/", get(|| async { Html("<title>Clock</title>") }));
    let server = TestServer::start(router).await;
    let page = Page::open().await;
    page.run_before_load(CLOCK).await;
    page.goto(&server.url("/")).await;
    (server, page)
}

/// A real turn of the browser: a timer without a delay is not one of the clock.
const TURN: &str = "new Promise(done => setTimeout(done))";

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn both_times_of_the_page_move_only_with_the_clock() {
    let (_server, page) = open().await;
    page.eval("window.__t = [performance.now(), Date.now()]")
        .await;
    page.eval("new Promise(done => setTimeout(done))").await;
    page.eval(TURN).await;
    page.expect(
        "no time passed",
        "performance.now() === __t[0] && Date.now() === __t[1]",
    )
    .await;
    page.eval("__clock.advance(1500)").await;
    page.expect(
        "both moved",
        "performance.now() === __t[0] + 1500 && Date.now() === __t[1] + 1500",
    )
    .await;
    page.eval("__clock.sleep(500)").await;
    page.expect(
        "a sleep moves both",
        "performance.now() === __t[0] + 2000 && Date.now() === __t[1] + 2000",
    )
    .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn each_timer_with_a_delay_waits_for_the_clock() {
    let (_server, page) = open().await;
    page.eval(
        "window.__ran = []; \
         window.__start = performance.now(); \
         const note = name => __ran.push([name, performance.now() - __start]); \
         setTimeout(note, 1, 'one'); \
         setTimeout(note, 2000, 'late'); \
         setTimeout(() => { note('first'); setTimeout(note, 10, 'nested'); }, 100); \
         setTimeout(note, 100, 'second'); \
         setTimeout(note, 0, 'zero'); \
         setTimeout(() => __ran.push(['none', 0]));",
    )
    .await;
    page.eval(TURN).await;
    page.expect(
        "only the timers without a delay ran",
        "JSON.stringify(__ran) === '[[\"zero\",0],[\"none\",0]]'",
    )
    .await;
    page.expect(
        "the delays of the others",
        "JSON.stringify(__clock.delays()) === '[1,2000,100,100]' && __clock.timers() === 4",
    )
    .await;
    page.eval("__clock.advance(110)").await;
    page.expect(
        "by due time, then by age, and a new one in the same advance",
        "JSON.stringify(__ran.slice(2)) === \
         '[[\"one\",1],[\"first\",100],[\"second\",100],[\"nested\",110]]'",
    )
    .await;
    page.expect("the late one waits", "__clock.timers() === 1")
        .await;
    page.eval("__clock.advance(1889)").await;
    page.expect("not early", "__clock.timers() === 1").await;
    page.eval("__clock.advance(1)").await;
    page.expect(
        "at its time",
        "__clock.timers() === 0 && __ran.at(-1)[1] === 2000",
    )
    .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn clear_timeout_works_for_both_kinds() {
    let (_server, page) = open().await;
    page.eval(
        "window.__ran = 0; \
         clearTimeout(setTimeout(() => __ran++, 50)); \
         clearTimeout(setTimeout(() => __ran++));",
    )
    .await;
    page.expect("no timer is left", "__clock.timers() === 0")
        .await;
    page.eval("__clock.advance(60)").await;
    page.eval(TURN).await;
    page.expect("neither ran", "__ran === 0").await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_timer_that_is_late_after_a_sleep_does_not_move_the_time_back() {
    let (_server, page) = open().await;
    page.eval(
        "window.__start = performance.now(); \
         window.__seen = []; \
         setTimeout(() => __seen.push(performance.now() - __start), 2000);",
    )
    .await;
    page.eval("__clock.sleep(10000); __clock.advance(0)").await;
    page.expect(
        "the late timer ran at the time after the sleep",
        "JSON.stringify(__seen) === '[10000]' && performance.now() - __start === 10000",
    )
    .await;
}

/// The driver of Safari sets such a limit for a script, with the `setTimeout`
/// of the page. `advance` must not run it.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_timer_of_a_billion_milliseconds_is_not_one_of_the_clock() {
    let (_server, page) = open().await;
    page.eval(
        "window.__ran = 0; \
         window.__long = setTimeout(() => __ran++, 1e9);",
    )
    .await;
    page.expect("the clock does not have it", "__clock.timers() === 0")
        .await;
    page.eval("__clock.advance(2e9)").await;
    page.eval(TURN).await;
    page.expect("it did not run", "__ran === 0").await;
    page.eval("clearTimeout(__long)").await;
}
