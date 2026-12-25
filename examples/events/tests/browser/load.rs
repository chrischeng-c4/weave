//! `load` in a headless Chromium (ADR 0028), with the page clock of
//! `weave-browser-test`.

use axum::Router;
use events::islands::loads::{Loads, LoadsProps};
use weave::{Csp, Security, view};
use weave_browser_test::{CLOCK, Page, TestServer};

use super::{clean, document, island_ready, pkg_dir};

/// The page with the island, and the page clock. The `.wasm` file waits for
/// the gate.
async fn open(mount: bool, gate: tokio::sync::watch::Sender<bool>) -> (TestServer, Page) {
    let app = events::app()
        .package_dir(pkg_dir())
        .security(Security::new().csp(Csp::new()))
        .route("/load", move |_| async move {
            document(view! { <p id="aborted"></p><Loads mount=mount/> })
        });
    let router: Router = app.into_router().layer(axum::middleware::from_fn(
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
    let router = router.route(
        "/favicon.ico",
        axum::routing::get(|| async { axum::http::StatusCode::NO_CONTENT }),
    );
    let server = TestServer::start(router).await;
    let page = Page::open().await;
    page.run_before_load(CLOCK).await;
    page.goto(&server.url("/load")).await;
    (server, page)
}

async fn ready() -> (TestServer, Page) {
    let (server, page) = open(false, tokio::sync::watch::Sender::new(true)).await;
    island_ready(&page, "loads").await;
    delays(&page, &[30_000]).await;
    (server, page)
}

async fn text_is(page: &Page, id: &str, text: &str) {
    page.wait_for(
        &format!("`{text}` in #{id}"),
        &format!("document.getElementById('{id}')?.textContent === '{text}'"),
    )
    .await;
}

/// Waits for exactly these delays of the timeouts of the page.
async fn delays(page: &Page, expected: &[u64]) {
    let expected = format!("{expected:?}").replace(' ', "");
    page.wait_for(
        &format!("the delays {expected}"),
        &format!("JSON.stringify(__clock.delays()) === '{expected}'"),
    )
    .await;
}

/// The server writes the loading state and the hydration keeps its nodes.
/// `running` is what the server wrote.
async fn hydration_keeps_the_nodes(mount: bool, running: &str) {
    let release = tokio::sync::watch::Sender::new(false);
    let (_server, page) = open(mount, release.clone()).await;
    page.expect(
        "the loading state of the server",
        &format!(
            "document.getElementById('running').textContent === '{running}' \
             && document.getElementById('value').textContent === '' \
             && document.getElementById('error').textContent === 'None'"
        ),
    )
    .await;
    page.eval(
        "window.__nodes = ['loads', 'value', 'error', 'running'] \
         .map(id => document.getElementById(id))",
    )
    .await;
    release.send_replace(true);
    island_ready(&page, "loads").await;
    // The request started: its time limit waits.
    delays(&page, &[30_000]).await;
    text_is(&page, "running", "true").await;
    page.click("#answer").await;
    text_is(&page, "value", "item 1").await;
    text_is(&page, "running", "false").await;
    delays(&page, &[]).await;
    page.expect(
        "the nodes of the server",
        "window.__nodes.every(node => node === document.getElementById(node.id))",
    )
    .await;
    clean(&page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_hydration_of_a_load_keeps_the_nodes() {
    hydration_keeps_the_nodes(false, "true").await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_hydration_keeps_the_nodes_when_on_mount_sets_the_key() {
    hydration_keeps_the_nodes(true, "false").await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn abort_signal_is_aborted_at_a_cancel() {
    let (_server, page) = ready().await;
    page.click("#next").await;
    // The function of the cancel saw its signal aborted.
    text_is(&page, "aborted", "true").await;
    delays(&page, &[30_000]).await;
    page.click("#next").await;
    delays(&page, &[30_000]).await;
    page.click("#ask").await;
    // The signal of item 2 is first asked for after its cancel.
    text_is(&page, "asked", "true,true,false").await;
    clean(&page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_time_limit_of_a_load_works_in_the_browser() {
    let (_server, page) = ready().await;
    page.eval("__clock.advance(29999)").await;
    text_is(&page, "error", "None").await;
    page.eval("__clock.advance(1)").await;
    text_is(&page, "error", "Some(TimedOut)").await;
    text_is(&page, "running", "false").await;
    text_is(&page, "aborted", "true").await;
    delays(&page, &[]).await;
    clean(&page, &[]).await;
}

/// A click wakes the future from outside a run of the driver: it is polled in
/// a microtask.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_future_that_is_woken_is_polled_in_a_microtask() {
    let (_server, page) = ready().await;
    let around = page
        .eval(
            "(async () => { \
                 const text = () => document.getElementById('value').textContent; \
                 document.getElementById('answer').click(); \
                 const at_once = text(); \
                 await new Promise(done => queueMicrotask(done)); \
                 return [at_once, text()]; \
             })()",
        )
        .await;
    assert_eq!(around, serde_json::json!(["", "item 1"]));
    delays(&page, &[]).await;
    clean(&page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_unmount_of_the_island_cancels_its_load() {
    let (_server, page) = ready().await;
    // As the form script does before a swap.
    page.eval(
        "document.querySelector('main') \
         .dispatchEvent(new Event('weave:before-swap', { bubbles: true }))",
    )
    .await;
    text_is(&page, "aborted", "true").await;
    delays(&page, &[]).await;
    clean(&page, &[]).await;
}
