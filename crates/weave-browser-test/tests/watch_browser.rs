//! What a browser sees of a server of `TestServer::watch`, and what the server
//! sees of the browser. Also what a page of `Page::open_basic` can do.
//! `WEAVE_BROWSER` chooses the browser.

use axum::Router;
use axum::body::{Body, Bytes};
use axum::http::{HeaderName, header};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::get;
use futures_util::{StreamExt, stream};
use weave_browser_test::{Page, TestServer};

const HTML: &str = r#"<!doctype html><title>Watch</title>
<link rel="icon" href="data:,">
<input id="line"><input id="files" type="file">
<button id="button">Button</button><p id="clicked"></p><p id="key"></p>
<a id="again" href="/?again">Again</a>
<script nonce="page">
  document.getElementById("button").onclick = () => clicked.textContent = "clicked";
  document.addEventListener("keydown", event => key.textContent = event.key);
</script>"#;

/// An event stream with one event, which then stays open. The browser asks
/// again soon after it ends.
async fn events() -> Response {
    let parts = stream::iter([Ok::<_, std::io::Error>(Bytes::from_static(
        b"retry: 50\ndata: one\n\n",
    ))])
    .chain(stream::pending());
    (
        [(header::CONTENT_TYPE, "text/event-stream")],
        Body::from_stream(parts),
    )
        .into_response()
}

/// A page with these policy headers, and an image that they can block.
fn with_policy(headers: &'static [(HeaderName, &'static str)]) -> axum::routing::MethodRouter {
    get(async move || {
        let mut answer =
            Html(r#"<!doctype html><link rel="icon" href="data:,"><img src="/image.png">"#)
                .into_response();
        for (name, value) in headers {
            answer
                .headers_mut()
                .append(name, value.parse().expect("a header value"));
        }
        answer
    })
}

fn router() -> Router {
    Router::new()
        .route(
            "/",
            get(async || {
                (
                    [(
                        header::CONTENT_SECURITY_POLICY,
                        "default-src 'none'; script-src 'nonce-page'; connect-src 'self'; \
                         img-src data:",
                    )],
                    Html(HTML),
                )
            }),
        )
        .route("/api", get(async || "got").post(async || "posted"))
        .route("/events", get(events))
        .route(
            "/blocked",
            with_policy(&[(
                header::CONTENT_SECURITY_POLICY,
                "default-src 'none'; img-src data:",
            )]),
        )
        .route(
            "/told",
            with_policy(&[(
                header::CONTENT_SECURITY_POLICY_REPORT_ONLY,
                "default-src 'none'; img-src data:",
            )]),
        )
        .route(
            "/theirs",
            with_policy(&[(
                header::CONTENT_SECURITY_POLICY,
                "img-src data:; report-uri /their-reports",
            )]),
        )
        .route(
            "/report-to",
            with_policy(&[(
                header::CONTENT_SECURITY_POLICY,
                "img-src data:; report-to nobody",
            )]),
        )
        .route(
            "/two",
            with_policy(&[
                (header::CONTENT_SECURITY_POLICY, "img-src data:"),
                (
                    header::CONTENT_SECURITY_POLICY,
                    "default-src 'self'; img-src data:",
                ),
            ]),
        )
        .route("/their-reports", axum::routing::post(async || ()))
        .route("/image.png", get(async || "no image"))
}

async fn open(path: &str) -> (TestServer, Page) {
    let server = TestServer::watch(router()).await;
    let page = Page::open_basic().await;
    page.goto(&server.url(path)).await;
    (server, page)
}

/// How often the server got a request with this method and path.
fn count(server: &TestServer, method: &str, path: &str) -> usize {
    let received = server.received();
    let all = received.iter();
    all.filter(|sent| sent.method == method && sent.path == path)
        .count()
}

/// Starts a `fetch` that writes its end into `window.end`.
fn fetch(method: &str) -> String {
    format!(
        "window.end = null; void fetch('/api', {{ method: '{method}' }})\
         .then(answer => answer.text()).then(text => window.end = text, \
         problem => window.end = 'failed: ' + problem.name)"
    )
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_basic_page_does_what_every_browser_can() {
    let (server, page) = open("/").await;
    page.mark_window().await;
    assert!(page.window_is_marked().await);
    page.click("#button").await;
    page.expect("the click", "clicked.textContent === 'clicked'")
        .await;
    page.type_into("#line", "text").await;
    page.expect("the text", "line.value === 'text'").await;
    page.press("Escape").await;
    page.expect("the key", "key.textContent === 'Escape'").await;
    let file = std::env::current_dir()
        .expect("a folder")
        .join("Cargo.toml");
    page.set_files("#files", &[file]).await;
    page.expect("the file", "files.files[0].name === 'Cargo.toml'")
        .await;
    page.reload().await;
    page.ensure(!page.window_is_marked().await, "a new page")
        .await;
    page.click("#again").await;
    page.wait_for("the next page", "location.search === '?again'")
        .await;
    server.wait_for_received("/", 3).await;
}

/// Also on Chromium and Firefox, or a test could use what Safari does not have.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_basic_page_has_no_console() {
    let (_server, page) = open("/").await;
    let problem = tokio::spawn(async move {
        page.console();
    })
    .await
    .expect_err("it must panic")
    .into_panic();
    let browser = std::env::var("WEAVE_BROWSER").unwrap_or_else(|_| "chromium".to_owned());
    assert_eq!(
        *problem.downcast::<String>().expect("a message"),
        format!("the browser `{browser}` has no `console` on a page from `Page::open_basic`")
    );
}

/// Chromium can send a request again when its connection closes without an
/// answer, also on a connection that it had only opened in advance. So the
/// count is at least the number of the fetches, and each fetch fails.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_refused_request_is_a_network_error() {
    let (server, page) = open("/").await;
    server.refuse("/api");
    for method in ["GET", "POST"] {
        for fetches in 1..=3 {
            page.eval(&fetch(method)).await;
            page.wait_for("the end", "window.end !== null").await;
            page.expect("a network error", "window.end === 'failed: TypeError'")
                .await;
            assert!(count(&server, method, "/api") >= fetches, "{method}");
        }
    }
    server.release();
    page.eval(&fetch("GET")).await;
    page.wait_for("the answer", "window.end === 'got'").await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_held_request_reaches_the_app_after_the_release() {
    let (server, page) = open("/").await;
    server.hold("/api");
    page.eval(&fetch("POST")).await;
    server.wait_for_received("/api", 1).await;
    page.expect("no answer", "window.end === null").await;
    server.release();
    page.wait_for("the answer", "window.end === 'posted'").await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_cut_stream_is_an_error_and_the_browser_asks_again() {
    let (server, page) = open("/").await;
    page.eval(
        "window.seen = []; window.source = new EventSource('/events'); \
         source.onmessage = event => seen.push(event.data); \
         source.onerror = () => seen.push('error'); null",
    )
    .await;
    page.wait_for("the first event", "seen.join() === 'one'")
        .await;
    assert_eq!(server.cut("/events"), 1);
    page.wait_for("the next stream", "seen.join() === 'one,error,one'")
        .await;
    server.wait_for_received("/events", 2).await;
}

/// `localhost` and `127.0.0.1` are two sites: a cookie of one does not go to
/// the other.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_localhost_url_is_another_site() {
    let (server, page) = open("/").await;
    page.eval("document.cookie = 'side=ip'").await;
    page.reload().await;
    page.goto(&server.localhost_url("/?other")).await;
    page.expect("the other host", "location.hostname === 'localhost'")
        .await;
    page.expect("no cookie", "document.cookie === ''").await;
    server.wait_for_received("/", 3).await;
    let pages: Vec<_> = server
        .received()
        .into_iter()
        .filter(|sent| sent.path.split('?').next() == Some("/"))
        .collect();
    assert_eq!(pages[1].header("cookie"), Some("side=ip"));
    assert_eq!(pages[2].path, "/?other");
    assert_eq!(pages[2].header("cookie"), None);
    let host = pages[2].header("host").expect("a host");
    assert!(host.starts_with("localhost:"), "{host}");
}

/// The reports after the page asked for the image, or did not.
async fn reports_of(path: &str, count: usize) -> (TestServer, Page) {
    let (server, page) = open(path).await;
    server.wait_for_report().await;
    let end = tokio::time::Instant::now() + server.timeout;
    while server.reports().len() < count {
        assert!(
            tokio::time::Instant::now() < end,
            "waited for {count} reports: {:?}",
            server.reports()
        );
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    for report in server.reports() {
        assert_eq!(report.directive, "img-src", "{path}");
        assert!(report.blocked.ends_with("/image.png"), "{report:?}");
        assert!(report.document.ends_with(path), "{report:?}");
    }
    (server, page)
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_violation_is_reported_and_stays_blocked() {
    let (server, _page) = reports_of("/blocked", 1).await;
    assert!(!server.reports()[0].report_only);
    assert_eq!(count(&server, "GET", "/image.png"), 0, "the rule holds");
    let received = server.received();
    assert!(
        received.iter().all(|sent| sent.method == "GET"),
        "a report is no received request: {received:?}"
    );
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_policy_that_only_reports_blocks_nothing() {
    let (server, _page) = reports_of("/told", 1).await;
    assert!(server.reports()[0].report_only);
    server.wait_for_received("/image.png", 1).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn an_address_of_the_app_gets_its_report_too() {
    let (server, _page) = reports_of("/theirs", 1).await;
    server.wait_for_received("/their-reports", 1).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_policy_with_report_to_is_reported() {
    reports_of("/report-to", 1).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn each_of_two_policy_headers_is_reported() {
    reports_of("/two", 2).await;
}
