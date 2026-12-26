//! `event_source` in a headless Chromium (ADR 0019). `hub.rs` is the server
//! side: the test decides when each event is sent.
//!
//! Run with:
//! `CARGO_TARGET_DIR=/tmp/cargo-target/weave cargo test -p events -- --include-ignored`

mod dev;
mod files;
mod http;
mod hub;
mod links;
mod links_cases;
mod links_criteria;
mod links_external;
mod links_forms;
mod links_history;
mod links_late;
mod links_leave;
mod live;
mod load;
#[path = "../common/pkg.rs"]
mod pkg;
mod restore;
mod slot;
mod styles;
mod tasks;
mod timers;
mod uploads;
mod version;
mod write;

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};

use axum::Router;
use axum::http::{StatusCode, header};
use axum::routing::get;
use events::islands::channels::{Channels, ChannelsProps};
use events::islands::lab::{Lab, LabProps};
use events::islands::rows::{Rows, RowsProps};
use events::islands::status::{Status, StatusProps};
use hub::Hub;
use weave::{App, Csp, PageResult, Security, Suspense, SuspenseProps, View, view};
use weave_browser_test::{Page, TestServer};

fn pkg_dir() -> PathBuf {
    static PKG: OnceLock<PathBuf> = OnceLock::new();
    PKG.get_or_init(|| pkg::build("events")).clone()
}

fn document(body: View) -> View {
    view! {
        <html><head><meta charset="utf-8"/><title>"Events"</title></head><body>
            <main>{body}</main>
        </body></html>
    }
}

fn lab(url: &str) -> View {
    let url = url.to_owned();
    view! { <Lab url=url outside="/outside".to_owned()/> }
}

/// An app with the page `/lab` whose island reads `url`, under the policy.
fn app(url: &'static str, routes: Router) -> App {
    events::app()
        .package_dir(pkg_dir())
        .security(Security::new().csp(Csp::new()))
        .route("/lab", move |_| async move { document(lab(url)) })
        .merge(routes)
}

async fn open(router: Router, path: &str) -> (TestServer, Page) {
    let router = router.route("/favicon.ico", get(|| async { StatusCode::NO_CONTENT }));
    let server = TestServer::start(router).await;
    let page = Page::open().await;
    page.goto(&server.url(path)).await;
    (server, page)
}

/// The lab with a `Hub` at `/feed`.
async fn start() -> (TestServer, Page, Hub) {
    let hub = Hub::new();
    let routes = hub.router("/feed").merge(hub.router("/outside"));
    let (server, page) = open(app("/feed", routes).into_router(), "/lab").await;
    (server, page, hub)
}

fn text(value: &str) -> String {
    serde_json::Value::from(value).to_string()
}

async fn state(page: &Page, state: &str) {
    page.wait_for(
        &format!("the state {state}"),
        &format!(
            "document.getElementById('state')?.textContent === {}",
            text(state)
        ),
    )
    .await;
}

/// Waits until the island that holds `#id` has its listeners. A click before
/// that is lost.
async fn island_ready(page: &Page, id: &str) {
    page.wait_for(
        "the island is ready",
        &format!(
            "document.getElementById({})?.dataset.hydrated === 'true'",
            text(id)
        ),
    )
    .await;
}

/// Waits for exactly these lines in the log.
async fn log(page: &Page, lines: &str) {
    page.wait_for(
        "the log",
        &format!(
            "document.getElementById('log')?.textContent === {}",
            text(lines)
        ),
    )
    .await;
}

/// Waits for exactly these states that an effect of `state()` saw.
async fn history(page: &Page, states: &str) {
    page.wait_for(
        "the states",
        &format!(
            "document.getElementById('history')?.textContent === {}",
            text(states)
        ),
    )
    .await;
}

/// Whether the tests run in Firefox. Where the two browsers differ, a test
/// asserts the known result of each one (ADR 0029, decision 11).
fn firefox() -> bool {
    std::env::var("WEAVE_BROWSER").is_ok_and(|browser| browser == "firefox")
}

/// The line that only Firefox writes for a stream that the server refuses, ends
/// with 204 or answers with another content type.
const REFUSED_STREAM: &str = "establish a connection to the server";

/// The post is over, and no form says that it failed: a page load that keeps
/// the page ends no post, also in Firefox (ADR 0011, decision 18).
async fn the_post_ended_without_an_error(page: &Page) {
    page.wait_for(
        "the end of the post",
        "!document.querySelector('main form[aria-busy]')",
    )
    .await;
    page.expect(
        "no error state",
        "!document.querySelector('main form[data-weave-error]')",
    )
    .await;
}

/// No violation of the policy, no error and no panic. `allowed` names lines of
/// the console that the test expects.
async fn clean(page: &Page, allowed: &[&str]) {
    page.ensure(
        page.violations().is_empty(),
        &format!("no violation: {:?}", page.violations()),
    )
    .await;
    let mut console = page.console();
    console.retain(|line| !allowed.iter().any(|part| line.contains(part)));
    page.ensure(
        console.is_empty(),
        &format!("no console message: {console:?}"),
    )
    .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn events_arrive_while_the_stream_is_open() {
    let (_server, page, hub) = start().await;
    let stream = hub.nth(0).await;
    state(&page, "Open").await;
    stream.send("data: one\n\n");
    log(&page, "message id= data=\"one\";").await;
    // A name, an ID that later events keep, more than one line, empty data.
    stream.send("event: named\nid: 4\ndata: a\ndata: b\n\n");
    stream.send("data:\n\n");
    // A block without `data:` is no event.
    stream.send("event: named\n\n");
    // JSON that fits, and text that is not JSON.
    stream.send("event: json\ndata: {\"done\":3}\n\n");
    stream.send("event: json\ndata: {oops\n\n");
    // A server can name an event `error`. A lost connection does not call it.
    stream.send("event: error\ndata: from-server\n\n");
    log(
        &page,
        "message id= data=\"one\";named id=4 data=\"a\\nb\";message id=4 data=\"\";\
         job=3;bad-json;error id=4 data=\"from-server\";",
    )
    .await;
    state(&page, "Open").await;
    clean(&page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn no_event_of_a_fast_stream_is_lost() {
    let (_server, page, hub) = start().await;
    let stream = hub.nth(0).await;
    let (mut one_piece, mut expected) = (String::new(), String::new());
    for number in 0..500 {
        one_piece.push_str(&format!("data: {number}\n\n"));
        expected.push_str(&format!("message id= data=\"{number}\";"));
    }
    stream.send(&one_piece);
    for number in 500..700 {
        stream.send(&format!("data: {number}\n\n"));
        expected.push_str(&format!("message id= data=\"{number}\";"));
    }
    log(&page, &expected).await;
    clean(&page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_broken_connection_comes_back_with_last_event_id() {
    let (_server, page, hub) = start().await;
    let first = hub.nth(0).await;
    assert_eq!(first.last_event_id, None);
    // A long wait before the browser tries again, so the state can be seen.
    first.send("retry: 1500\nid: 7\ndata: before\n\n");
    log(&page, "message id=7 data=\"before\";").await;
    first.end();
    state(&page, "Connecting").await;
    let second = hub.nth(1).await;
    assert_eq!(second.last_event_id.as_deref(), Some("7"));
    state(&page, "Open").await;
    second.send("data: after\n\n");
    log(
        &page,
        "message id=7 data=\"before\";message id=7 data=\"after\";",
    )
    .await;
    // The connection that ended logs nothing of its own.
    clean(&page, &["Failed to load resource", "ERR_"]).await;
}

/// The server refuses: the state is `Closed` and there is one request. Then
/// `reopen` makes one more.
async fn gives_up(path: &'static str, status: StatusCode, kind: &'static str) {
    let hits = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&hits);
    let routes = Router::new().route(
        path,
        get(move || {
            count.fetch_add(1, Ordering::SeqCst);
            async move { (status, [(header::CONTENT_TYPE, kind)], "") }
        }),
    );
    let (_server, page) = open(app(path, routes).into_router(), "/lab").await;
    state(&page, "Closed").await;
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    page.click("#reopen").await;
    page.wait_for(
        "the second request",
        &format!(
            "performance.getEntriesByType('resource').filter(e => e.name.endsWith('{path}')).length === 2"
        ),
    )
    .await;
    state(&page, "Closed").await;
    assert_eq!(hits.load(Ordering::SeqCst), 2);
    log(&page, "").await;
    // The browser writes its own line about the refused answer.
    clean(
        &page,
        &["Failed to load resource", "EventSource", REFUSED_STREAM],
    )
    .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn status_500_closes_for_good() {
    gives_up(
        "/f500",
        StatusCode::INTERNAL_SERVER_ERROR,
        "text/event-stream",
    )
    .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn status_204_closes_for_good() {
    gives_up("/f204", StatusCode::NO_CONTENT, "text/event-stream").await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn another_content_type_closes_for_good() {
    gives_up("/ftext", StatusCode::OK, "text/plain").await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn close_and_reopen_keep_at_most_one_connection() {
    let (_server, page, hub) = start().await;
    let first = hub.nth(0).await;
    state(&page, "Open").await;
    page.click("#close").await;
    state(&page, "Closed").await;
    first.closed().await;
    page.click("#close").await;
    state(&page, "Closed").await;
    assert_eq!(hub.count(), 1);

    page.click("#reopen").await;
    let second = hub.nth(1).await;
    state(&page, "Open").await;
    second.send("id: 3\ndata: two\n\n");
    log(&page, "message id=3 data=\"two\";").await;

    // The old connection closes first. A new one has no `Last-Event-ID`.
    page.click("#reopen").await;
    second.closed().await;
    let third = hub.nth(2).await;
    assert_eq!(third.last_event_id, None);
    state(&page, "Open").await;
    third.send("data: three\n\n");
    log(
        &page,
        "message id=3 data=\"two\";message id= data=\"three\";",
    )
    .await;
    assert_eq!(hub.live(), 1);
    clean(&page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn close_in_a_handler_stops_the_other_handlers_and_queued_events() {
    let (_server, page, hub) = start().await;
    let stream = hub.nth(0).await;
    stream.send("event: close\ndata: 1\n\ndata: 2\n\ndata: 3\n\n");
    stream.closed().await;
    state(&page, "Closed").await;
    log(&page, "close id= data=\"1\";").await;
    clean(&page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn reopen_in_a_handler_leaves_the_old_events_behind() {
    let (_server, page, hub) = start().await;
    let first = hub.nth(0).await;
    first.send("event: reopen\ndata: 1\n\ndata: 2\n\n");
    first.closed().await;
    let second = hub.nth(1).await;
    state(&page, "Open").await;
    second.send("data: new\n\n");
    log(&page, "reopen id= data=\"1\";message id= data=\"new\";").await;
    assert_eq!(hub.live(), 1);
    clean(&page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_handler_can_add_a_handler() {
    let (_server, page, hub) = start().await;
    let stream = hub.nth(0).await;
    stream.send("event: add\ndata: x\n\n");
    stream.send("event: late\ndata: y\n\n");
    log(&page, "late id= data=\"y\";").await;
    clean(&page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_handler_can_remove_the_part_that_owns_the_source() {
    let (_server, page, hub) = start().await;
    let first = hub.nth(0).await;
    first.send("event: unmount\ndata: 1\n\ndata: 2\n\ndata: 3\n\n");
    first.closed().await;
    page.wait_for("the part is gone", "document.getElementById('hidden')")
        .await;
    log(&page, "unmount id= data=\"1\";").await;
    // The part comes back with a new connection, and only one.
    page.click("#toggle").await;
    let second = hub.nth(1).await;
    state(&page, "Open").await;
    second.send("data: again\n\n");
    log(&page, "unmount id= data=\"1\";message id= data=\"again\";").await;
    page.click("#toggle").await;
    second.closed().await;
    assert_eq!(hub.count(), 2);
    clean(&page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_handler_can_unmount_its_island() {
    let (_server, page, hub) = start().await;
    let stream = hub.nth(0).await;
    stream.send("event: swap\ndata: 1\n\ndata: 2\n\ndata: 3\n\n");
    stream.closed().await;
    page.wait_for("the island is gone", "!document.getElementById('log')")
        .await;
    assert_eq!(hub.count(), 1);
    // A handler of the gone island would panic, and the console would show it.
    clean(&page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_source_made_outside_a_scope_stays_open() {
    let (_server, page, hub) = start().await;
    hub.nth(0).await;
    state(&page, "Open").await;
    page.click("#outside").await;
    let outside = hub.nth(1).await;
    outside.send("data: 1\n\n");
    log(&page, "outside id= data=\"1\";").await;
    assert!(!outside.is_closed());
    clean(&page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_form_swap_closes_the_old_source_and_opens_a_new_one() {
    let hub = Hub::new();
    let page_of = || {
        document(view! {
            <form method="post"><button id="send">"Send"</button></form>
            {lab("/feed")}
        })
    };
    let app = events::app()
        .package_dir(pkg_dir())
        .security(Security::new().csp(Csp::new()))
        .route("/form", move |_| async move { page_of() })
        .action("/form", move |_| async move {
            PageResult::from(page_of()).status(422)
        })
        .merge(hub.router("/feed"));
    let (_server, page) = open(app.into_router(), "/form").await;
    let first = hub.nth(0).await;
    state(&page, "Open").await;
    page.click("#send").await;
    first.closed().await;
    let second = hub.nth(1).await;
    state(&page, "Open").await;
    second.send("data: new\n\n");
    log(&page, "message id= data=\"new\";").await;
    assert_eq!(hub.live(), 1);
    clean(&page, &["status of 422"]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn an_island_of_a_late_part_reads_its_stream() {
    let hub = Hub::new();
    let app = app("/feed", hub.router("/feed")).route("/stream", |_| async {
        document(view! {
            <Suspense fallback="Loading" content={async {
                tokio::task::yield_now().await;
                lab("/feed")
            }}/>
        })
    });
    let (_server, page) = open(app.into_router(), "/stream").await;
    let stream = hub.nth(0).await;
    state(&page, "Open").await;
    stream.send("data: late\n\n");
    log(&page, "message id= data=\"late\";").await;
    assert_eq!(hub.count(), 1);
    clean(&page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_reload_ends_the_connection() {
    let (_server, page, hub) = start().await;
    let first = hub.nth(0).await;
    state(&page, "Open").await;
    page.reload().await;
    first.closed().await;
    hub.nth(1).await;
    state(&page, "Open").await;
    clean(&page, &[]).await;
}

/// The browser keeps a page that the reader leaves, to show it again. Its
/// connections must not stay with it: with HTTP/1.1 there are about six.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn pages_that_the_browser_keeps_hold_no_connection() {
    let (server, page, hub) = start().await;
    for number in 1..10 {
        let before = hub.nth(number - 1).await;
        state(&page, "Open").await;
        page.goto(&server.url(&format!("/lab?page={number}"))).await;
        before.closed().await;
    }
    hub.nth(9).await;
    state(&page, "Open").await;
    assert_eq!(hub.live(), 1);
    clean(&page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_page_that_comes_back_connects_again() {
    let (_server, page, hub) = start().await;
    let first = hub.nth(0).await;
    state(&page, "Open").await;
    history(&page, "Connecting;Open;").await;
    first.send("data: before\n\n");
    log(&page, "message id= data=\"before\";").await;
    page.mark_window().await;
    page.eval("location.assign('about:blank')").await;
    first.closed().await;
    page.eval("history.back()").await;
    let second = hub.nth(1).await;
    state(&page, "Open").await;
    // Firefox does not keep a page with an open stream: it loads it again.
    let (window, states, lines) = if firefox() {
        (false, "Connecting;Open;", "message id= data=\"after\";")
    } else {
        (
            true,
            "Connecting;Open;Connecting;Open;",
            "message id= data=\"before\";message id= data=\"after\";",
        )
    };
    page.ensure(page.window_is_marked().await == window, "the known page")
        .await;
    history(&page, states).await;
    second.send("data: after\n\n");
    log(&page, lines).await;
    assert_eq!(hub.live(), 1);
    clean(&page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_closed_source_stays_closed_when_the_page_comes_back() {
    let (_server, page, hub) = start().await;
    hub.nth(0).await;
    state(&page, "Open").await;
    page.click("#close").await;
    state(&page, "Closed").await;
    page.mark_window().await;
    page.eval("location.assign('about:blank')").await;
    page.wait_for("the other page", "location.href === 'about:blank'")
        .await;
    page.eval("history.back()").await;
    page.wait_for("the kept page", "document.getElementById('state')")
        .await;
    page.ensure(page.window_is_marked().await, "the kept page")
        .await;
    state(&page, "Closed").await;
    assert_eq!(hub.count(), 1);
    clean(&page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_refused_source_stays_closed_when_the_page_comes_back() {
    let hits = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&hits);
    let routes = Router::new().route(
        "/refused",
        get(move || {
            count.fetch_add(1, Ordering::SeqCst);
            async { StatusCode::UNAUTHORIZED }
        }),
    );
    let (_server, page) = open(app("/refused", routes).into_router(), "/lab").await;
    state(&page, "Closed").await;
    page.mark_window().await;
    page.eval("location.assign('about:blank')").await;
    page.wait_for("the other page", "location.href === 'about:blank'")
        .await;
    page.eval("history.back()").await;
    page.wait_for("the kept page", "document.getElementById('state')")
        .await;
    page.ensure(page.window_is_marked().await, "the kept page")
        .await;
    state(&page, "Closed").await;
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    clean(
        &page,
        &["Failed to load resource", "EventSource", REFUSED_STREAM],
    )
    .await;
}

/// The server does not answer: the source stays `Connecting`, and the unmount
/// ends the request.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_source_that_never_opened_closes_with_its_part() {
    struct OnDrop(tokio::sync::mpsc::UnboundedSender<()>);
    impl Drop for OnDrop {
        fn drop(&mut self) {
            let _ = self.0.send(());
        }
    }
    let (dropped, mut seen) = tokio::sync::mpsc::unbounded_channel();
    let routes = Router::new().route(
        "/slow",
        get(move || {
            let guard = OnDrop(dropped.clone());
            async move {
                let _guard = guard;
                std::future::pending::<()>().await;
            }
        }),
    );
    let (_server, page) = open(app("/slow", routes).into_router(), "/lab").await;
    state(&page, "Connecting").await;
    // The server writes `Connecting` too.
    island_ready(&page, "lab").await;
    page.click("#toggle").await;
    tokio::time::timeout(std::time::Duration::from_secs(10), seen.recv())
        .await
        .expect("the request ends")
        .expect("the channel lives");
    clean(&page, &[]).await;
}

/// The browser asks below the prefix of `base_path`.
async fn under_a_prefix(router: Router, hub: &Hub) {
    let (_server, page) = open(router, "/app/lab").await;
    let stream = hub.nth(0).await;
    state(&page, "Open").await;
    stream.send("data: here\n\n");
    log(&page, "message id= data=\"here\";").await;
    let asked = page.requests();
    page.ensure(
        asked
            .iter()
            .any(|request| request.url.ends_with("/app/feed")),
        "the request below the prefix",
    )
    .await;
    clean(&page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_path_gets_the_base_path() {
    let hub = Hub::new();
    let app = app("/feed", hub.router("/feed")).base_path("/app");
    // As a proxy that strips the prefix.
    let router = Router::new().nest("/app", app.into_router());
    under_a_prefix(router, &hub).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_path_gets_the_nested_base_path() {
    let hub = Hub::new();
    let app = app("/feed", hub.router("/feed")).base_path_nested("/app");
    under_a_prefix(app.into_router(), &hub).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_state_that_does_not_change_runs_no_effect() {
    let (_server, page, hub) = start().await;
    hub.nth(0).await;
    state(&page, "Open").await;
    page.click("#close").await;
    page.click("#close").await;
    state(&page, "Closed").await;
    history(&page, "Connecting;Open;Closed;").await;
    clean(&page, &[]).await;
}

/// The page `/island` with `body`, and a `Hub` at `/feed`.
async fn start_with(body: fn() -> View) -> (TestServer, Page, Hub) {
    let hub = Hub::new();
    let app = app("/feed", hub.router("/feed"))
        .route("/island", move |_| async move { document(body()) });
    let (server, page) = open(app.into_router(), "/island").await;
    (server, page, hub)
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn an_effect_that_runs_again_replaces_its_source() {
    let (_server, page, hub) = start_with(|| view! { <Channels url="/feed".to_owned()/> }).await;
    let mut before = hub.with_query("channel=0").await;
    for number in 1..4 {
        page.click("#next").await;
        before.closed().await;
        before = hub.with_query(&format!("channel={number}")).await;
        assert_eq!(hub.live(), 1);
    }
    before.send("data: last\n\n");
    log(&page, "3:last;").await;
    clean(&page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_removed_item_closes_only_its_source() {
    let (_server, page, hub) = start_with(|| view! { <Rows url="/feed".to_owned()/> }).await;
    let first = hub.with_query("row=1").await;
    let second = hub.with_query("row=2").await;
    let third = hub.with_query("row=3").await;
    page.click("#remove").await;
    second.closed().await;
    first.send("data: one\n\n");
    third.send("data: three\n\n");
    page.wait_for(
        "the other rows",
        "document.getElementById('row-1').textContent === 'one' \
         && document.getElementById('row-3').textContent === 'three' \
         && !document.getElementById('row-2')",
    )
    .await;
    assert_eq!((hub.count(), hub.live()), (3, 2));
    clean(&page, &[]).await;
}

/// The browser does not take this URL, so the source fails when the island
/// makes it.
const BAD_URL: &str = "http://[";

/// The state is `Closed` in the end, and the hydration kept the nodes of the
/// server, which wrote `Connecting`.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_url_that_the_browser_refuses_hydrates_and_then_is_closed() {
    let release = tokio::sync::watch::Sender::new(false);
    let gate = release.clone();
    let app = app("/feed", Router::new()).route("/island", |_| async {
        document(view! { <Status url=BAD_URL.to_owned() act=String::new()/> })
    });
    let router = app.into_router().layer(axum::middleware::from_fn(
        move |request: axum::extract::Request, next: axum::middleware::Next| {
            let mut open = gate.subscribe();
            async move {
                if request.uri().path().ends_with(".wasm") {
                    open.wait_for(|open| *open).await.expect("the gate lives");
                }
                next.run(request).await
            }
        },
    ));
    let router = router.route("/favicon.ico", get(|| async { StatusCode::NO_CONTENT }));
    let server = TestServer::start(router).await;
    let page = Page::open().await;
    // The module script waits for the file, so the load event does not.
    page.goto(&server.url("/island")).await;
    page.expect(
        "the server wrote Connecting",
        "document.getElementById('text').className === 'Connecting' \
         && document.getElementById('waiting')",
    )
    .await;
    page.eval(
        "window.__part = document.getElementById('part'); \
         window.__text = document.getElementById('text')",
    )
    .await;
    release.send_replace(true);
    page.wait_for(
        "the refusal",
        "document.getElementById('text').textContent === 'Closed' \
         && document.getElementById('text').className === 'Closed' \
         && document.getElementById('gave-up') && !document.getElementById('waiting')",
    )
    .await;
    page.expect(
        "the nodes of the server",
        "document.getElementById('part') === window.__part \
         && document.getElementById('text') === window.__text",
    )
    .await;
    clean(&page, &[]).await;
}

/// The hook runs before the refusal is written.
async fn refused_and(act: &str, shows: &str) {
    let act = act.to_owned();
    let app = app("/feed", Router::new()).route("/island", move |_| {
        let act = act.clone();
        async move { document(view! { <Status url=BAD_URL.to_owned() act=act/> }) }
    });
    let (_server, page) = open(app.into_router(), "/island").await;
    page.wait_for("the end", shows).await;
    // A later task than the one of the refusal.
    page.eval("new Promise(done => setTimeout(done))").await;
    page.expect("the same after the refusal", shows).await;
    clean(&page, &[]).await;
}

const CLOSED: &str = "document.getElementById('text')?.textContent === 'Closed' \
     && document.getElementById('gave-up')";

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_refused_source_can_be_closed_at_once() {
    refused_and("close", CLOSED).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_refused_source_can_be_opened_again_at_once() {
    refused_and("reopen", CLOSED).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_refused_source_can_be_unmounted_at_once() {
    refused_and("unmount", "document.getElementById('hidden')").await;
}
