//! The reload script of the development mode in a headless Chromium
//! (ADR 0002).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use axum::http::StatusCode;
use axum::response::IntoResponse;
use weave::{App, view};
use weave_browser_test::{Page, TestServer};

use crate::hub::Hub;
use crate::{REFUSED_STREAM, clean, document, firefox, open, pkg_dir};

/// The path of the stream of the reload script.
const EVENTS: &str = "/_weave/dev/events";

/// An app in the development mode, with the build `b1`, under the policy.
fn dev_app() -> App {
    events::app()
        .package_dir(pkg_dir())
        .security(weave::Security::new().csp(weave::Csp::new()))
        .dev("b1")
        .route("/page", |_| async { document(view! { <p>"Page"</p> }) })
}

/// The page `/page` of the app, with a `Hub` in place of its stream. Set
/// `refuse` to answer the next request for the stream with 503.
async fn start() -> (TestServer, Page, Hub, Arc<AtomicBool>) {
    let hub = Hub::new();
    let refuse = Arc::new(AtomicBool::new(false));
    let gate = Arc::clone(&refuse);
    let router = hub
        .router(EVENTS)
        .layer(axum::middleware::from_fn(
            move |request: axum::extract::Request, next: axum::middleware::Next| {
                let refused = gate.swap(false, Ordering::SeqCst);
                async move {
                    if refused {
                        StatusCode::SERVICE_UNAVAILABLE.into_response()
                    } else {
                        next.run(request).await
                    }
                }
            },
        ))
        .fallback_service(dev_app().into_router());
    let (server, page) = open(router, "/page").await;
    (server, page, hub, refuse)
}

/// Waits until the page was loaded again.
async fn loaded_again(page: &Page) {
    page.wait_for(
        "the reload",
        "!window.__weaveMark && document.readyState === 'complete'",
    )
    .await;
}

/// Counts in `window.__made` the connections that the page opens from now on.
const COUNT: &str = "window.__made = 0; \
     window.EventSource = class extends EventSource { \
         constructor(url) { super(url); window.__made++; } \
     }";

fn transition(name: &str, persisted: bool) -> String {
    format!("dispatchEvent(new PageTransitionEvent('{name}', {{ persisted: {persisted} }}))")
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn kept_pages_of_the_development_mode_hold_no_connection() {
    let (server, page) = open(dev_app().into_router(), "/page").await;
    for number in 2..=9 {
        page.goto(&server.url(&format!("/page?page={number}")))
            .await;
    }
    clean(&page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_kept_page_comes_back_and_loads_a_new_build() {
    let (_server, page, hub, _) = start().await;
    let first = hub.nth(0).await;
    first.send("data: b1\n\n");
    page.mark_window().await;
    page.eval("location.assign('about:blank')").await;
    first.closed().await;
    page.eval("history.back()").await;
    let second = hub.nth(1).await;
    // Firefox does not keep a page with an open stream: it loads it again.
    page.ensure(page.window_is_marked().await != firefox(), "the known page")
        .await;
    assert_eq!((hub.count(), hub.live()), (2, 1));
    page.mark_window().await;
    // The server has another build now.
    second.send("data: b2\n\n");
    loaded_again(&page).await;
    hub.nth(2).await;
    clean(&page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_restart_of_the_server_loads_the_page_again() {
    let (_server, page, hub, refuse) = start().await;
    let first = hub.nth(0).await;
    first.send("retry: 100\ndata: b1\n\n");
    page.mark_window().await;
    // The server goes away, and the browser gets an error status once. Only
    // the script connects again after that.
    refuse.store(true, Ordering::SeqCst);
    first.end();
    let second = hub.nth(1).await;
    second.send("data: b2\n\n");
    loaded_again(&page).await;
    clean(
        &page,
        &["Failed to load resource", "EventSource", REFUSED_STREAM],
    )
    .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_kept_page_drops_the_retry_that_waits() {
    let (_server, page, hub, refuse) = start().await;
    let first = hub.nth(0).await;
    first.send("retry: 100\ndata: b1\n\n");
    page.eval(COUNT).await;
    // A longer wait, so that the page can be left before the retry.
    page.eval(
        "window.__later = setTimeout; \
         window.setTimeout = run => { window.__waits = true; return __later(run, 1000); }",
    )
    .await;
    refuse.store(true, Ordering::SeqCst);
    first.end();
    page.wait_for("the retry", "window.__waits").await;
    page.eval(&transition("pagehide", true)).await;
    // A timer that was set later, so it runs after the retry would.
    page.eval("new Promise(done => __later(done, 1000))").await;
    page.expect("no connection while away", "window.__made === 0")
        .await;
    page.eval(&transition("pageshow", true)).await;
    page.expect("one new connection", "window.__made === 1")
        .await;
    hub.nth(1).await;
    clean(
        &page,
        &["Failed to load resource", "EventSource", REFUSED_STREAM],
    )
    .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_page_that_is_not_kept_leaves_the_connection_alone() {
    let (_server, page, hub, _) = start().await;
    let first = hub.nth(0).await;
    page.eval(COUNT).await;
    page.eval(&transition("pageshow", false)).await;
    page.expect("no second connection", "window.__made === 0")
        .await;
    page.eval(&transition("pagehide", false)).await;
    page.mark_window().await;
    first.send("data: b2\n\n");
    loaded_again(&page).await;
    clean(&page, &[]).await;
}
