//! The browser host of `weave-async` in a headless Chromium (ADR 0028), with
//! the page clock of `weave-browser-test`.

use axum::Router;
use events::islands::timers::{
    Month, MonthProps, Short, ShortProps, Spin, SpinProps, Timers, TimersProps, Wake, WakeProps,
};
use weave::{Csp, PageResult, Security, View, view};
use weave_browser_test::{CLOCK, Page, TestServer};

use super::{clean, document, island_ready, pkg_dir};

const DAY: u64 = 24 * 60 * 60 * 1000;

/// The most that `setTimeout` takes, in milliseconds.
const LONGEST: u64 = i32::MAX as u64;

/// The page with `body`, with the page clock. A form of the page gets an
/// answer without an island.
async fn open(body: fn() -> View) -> (TestServer, Page) {
    let app = events::app()
        .package_dir(pkg_dir())
        .security(Security::new().csp(Csp::new()))
        .route("/timers", move |_| async move { document(body()) })
        .action("/timers", |_| async {
            PageResult::from(document(view! { <p id="gone">"No island"</p> })).status(422)
        });
    let router: Router = app.into_router().route(
        "/favicon.ico",
        axum::routing::get(|| async { axum::http::StatusCode::NO_CONTENT }),
    );
    let server = TestServer::start(router).await;
    let page = Page::open().await;
    page.run_before_load(CLOCK).await;
    page.goto(&server.url("/timers")).await;
    (server, page)
}

fn timers_and_a_form() -> View {
    view! {
        <form method="post"><button id="send">"Send"</button></form>
        <Timers/>
    }
}

async fn text_is(page: &Page, id: &str, text: &str) {
    page.wait_for(
        &format!("`{text}` in #{id}"),
        &format!("document.getElementById('{id}')?.textContent === '{text}'"),
    )
    .await;
}

/// The delays of the timeouts that the page has now, as JSON.
async fn delays(page: &Page, expected: &[u64]) {
    let expected = format!("{expected:?}").replace(' ', "");
    page.expect(
        &format!("the delays {expected}"),
        &format!("JSON.stringify(__clock.delays()) === '{expected}'"),
    )
    .await;
}

async fn advance(page: &Page, ms: u64) {
    page.eval(&format!("__clock.advance({ms})")).await;
}

#[tokio::test]
#[ignore = "needs Chromium"]
async fn a_timeout_an_interval_and_a_pause_work_in_an_island() {
    let (_server, page) = open(timers_and_a_form).await;
    island_ready(&page, "timers").await;
    // One `setTimeout`, for the next due time: the interval.
    delays(&page, &[2000]).await;
    advance(&page, 1999).await;
    text_is(&page, "ticks", "0").await;
    advance(&page, 1).await;
    text_is(&page, "ticks", "1").await;
    delays(&page, &[2000]).await;
    advance(&page, 1500).await;
    // Half a second is left of the interval, and 1.5 of the timeout.
    page.click("#pause").await;
    delays(&page, &[1500]).await;
    advance(&page, 1499).await;
    text_is(&page, "done", "false").await;
    advance(&page, 1).await;
    text_is(&page, "done", "true").await;
    text_is(&page, "ticks", "1").await;
    delays(&page, &[]).await;
    advance(&page, 10_000).await;
    text_is(&page, "ticks", "1").await;
    page.click("#resume").await;
    delays(&page, &[500]).await;
    advance(&page, 500).await;
    text_is(&page, "ticks", "2").await;
    delays(&page, &[2000]).await;
    clean(&page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium"]
async fn the_end_of_a_part_stops_its_timer() {
    let (_server, page) = open(timers_and_a_form).await;
    island_ready(&page, "timers").await;
    page.click("#part").await;
    // The timer of the part is the next one now.
    delays(&page, &[1000]).await;
    page.click("#part").await;
    text_is(&page, "no-part", "No part").await;
    delays(&page, &[2000]).await;
    clean(&page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium"]
async fn an_unmount_of_the_island_leaves_no_set_timeout() {
    let (_server, page) = open(timers_and_a_form).await;
    island_ready(&page, "timers").await;
    delays(&page, &[2000]).await;
    // As the form script does before a swap.
    page.eval(
        "document.querySelector('main') \
         .dispatchEvent(new Event('weave:before-swap', { bubbles: true }))",
    )
    .await;
    page.expect("the island is gone", "!document.getElementById('timers')")
        .await;
    delays(&page, &[]).await;
    clean(&page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium"]
async fn a_form_swap_leaves_no_set_timeout() {
    let (_server, page) = open(timers_and_a_form).await;
    island_ready(&page, "timers").await;
    page.click("#part").await;
    delays(&page, &[1000]).await;
    page.mark_window().await;
    page.click("#send").await;
    text_is(&page, "gone", "No island").await;
    assert!(
        page.window_is_marked().await,
        "the form was swapped in place"
    );
    delays(&page, &[]).await;
    clean(&page, &["status of 422"]).await;
}

#[tokio::test]
#[ignore = "needs Chromium"]
async fn a_timer_of_zero_that_sets_itself_again_does_not_block_the_page() {
    let (_server, page) = open(|| view! { <Spin/> }).await;
    island_ready(&page, "spin").await;
    delays(&page, &[]).await;
    page.click("#start").await;
    // A run stops after 1,000 steps, and the browser gets its turn.
    page.wait_for(
        "more than one run",
        "Number(document.getElementById('spins').textContent) > 2000",
    )
    .await;
    page.click("#click").await;
    text_is(&page, "clicks", "1").await;
    page.click("#stop").await;
    let after = page
        .eval("document.getElementById('spins').textContent")
        .await;
    // Real time, in which a chain of timers of zero runs many times.
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    let later = page
        .eval("document.getElementById('spins').textContent")
        .await;
    assert_eq!(after, later, "stopped");
    clean(&page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium"]
async fn a_time_of_30_days_does_not_run_at_once() {
    let (_server, page) = open(|| view! { <Month/> }).await;
    island_ready(&page, "month").await;
    // `setTimeout` cannot take the whole time: it is split.
    delays(&page, &[LONGEST]).await;
    text_is(&page, "month", "false").await;
    advance(&page, LONGEST).await;
    text_is(&page, "month", "false").await;
    delays(&page, &[30 * DAY - LONGEST]).await;
    advance(&page, 30 * DAY - LONGEST - 1).await;
    text_is(&page, "month", "false").await;
    advance(&page, 1).await;
    text_is(&page, "month", "true").await;
    delays(&page, &[]).await;
    clean(&page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium"]
async fn a_time_with_a_part_of_a_millisecond_is_rounded_up() {
    let (_server, page) = open(|| view! { <Short/> }).await;
    island_ready(&page, "short").await;
    // Not 1: the run would be early.
    delays(&page, &[2]).await;
    advance(&page, 2).await;
    text_is(&page, "short", "true").await;
    delays(&page, &[]).await;
    clean(&page, &[]).await;
}

/// The text of `#state` right after a click on `button`, and after the
/// microtasks that the click queued.
async fn states_around(page: &Page, button: &str) -> serde_json::Value {
    page.eval(&format!(
        "(async () => {{ \
             const text = () => document.getElementById('state').textContent; \
             document.getElementById('{button}').click(); \
             const at_once = text(); \
             await new Promise(done => queueMicrotask(done)); \
             return [at_once, text()]; \
         }})()"
    ))
    .await
}

#[tokio::test]
#[ignore = "needs Chromium"]
async fn a_future_is_polled_in_a_microtask_when_it_is_new_and_when_it_is_woken() {
    let (_server, page) = open(|| view! { <Wake/> }).await;
    island_ready(&page, "wake").await;
    assert_eq!(
        states_around(&page, "spawn").await,
        serde_json::json!(["new", "polled"])
    );
    assert_eq!(
        states_around(&page, "wake-up").await,
        serde_json::json!(["polled", "woken"])
    );
    delays(&page, &[]).await;
    clean(&page, &[]).await;
}
