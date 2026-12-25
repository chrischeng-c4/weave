//! `weave::http::Request` and the abort of a `#[server]` call in a headless
//! Chromium (ADR 0028, decisions 53 and 54).

use std::time::Duration;

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::Request;
use axum::http::{HeaderMap, Method, StatusCode, Uri, header};
use axum::response::IntoResponse;
use axum::routing::{any, get};
use events::islands::requests::{Requests, RequestsProps};
use futures_util::StreamExt;
use weave::{Csp, Security, view};
use weave_browser_test::{CLOCK, Page, PostRule, TestServer};

use super::{clean, document, firefox, island_ready, pkg_dir};

/// Says what the server got.
async fn echo(method: Method, uri: Uri, headers: HeaderMap, body: Bytes) -> impl IntoResponse {
    let read = |name: &str| {
        let value = headers.get(name).and_then(|value| value.to_str().ok());
        value.unwrap_or("-").to_owned()
    };
    format!(
        "{method} {uri} app={} type={} body={}",
        read("x-app"),
        read("content-type"),
        String::from_utf8_lossy(&body)
    )
}

/// An answer with 429, a JSON body and `Retry-After`.
fn busy(after: &'static str) -> axum::routing::MethodRouter {
    any(async move || {
        (
            StatusCode::TOO_MANY_REQUESTS,
            [(header::RETRY_AFTER, after)],
            r#"{"message":"full"}"#,
        )
    })
}

fn api() -> Router {
    Router::new()
        .route("/echo", any(echo))
        .route("/empty", any(async || StatusCode::NO_CONTENT))
        .route("/order", any(async |request: Request| request.into_body()))
        .route("/busy", busy("7"))
        // The time of the page in these tests is between 2020 and 2099.
        .route("/later", busy("Thu, 31 Dec 2099 23:59:59 GMT"))
        .route("/over", busy("Sun, 06 Nov 1994 08:49:37 GMT"))
        .route("/plain", any(async || (StatusCode::BAD_GATEWAY, "down")))
        .route(
            "/moved",
            any(async || axum::response::Redirect::to("/api/echo")),
        )
}

/// A body whose connection is lost after the first bytes.
pub(super) fn broken() -> Body {
    let parts = [Ok("[1"), Err(std::io::Error::other("lost"))];
    // The first bytes go out before the error.
    let parts = futures_util::stream::iter(parts).then(async |part| {
        if part.is_err() {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        part
    });
    Body::from_stream(parts)
}

/// `send`, and `send_with_progress`: both have the same rules (ADR 0030,
/// decision 13).
pub(super) const BOTH_WAYS: [bool; 2] = [false, true];

/// The page with an island that asks `path`, in an app below `base`. The
/// failure of a test names the way.
async fn open(base: &str, path: &'static str, progress: bool) -> (TestServer, Page) {
    open_with(base, path, progress, |router| router).await
}

/// `change` gets the whole router.
async fn open_with(
    base: &str,
    path: &'static str,
    progress: bool,
    change: impl FnOnce(Router) -> Router,
) -> (TestServer, Page) {
    println!("send_with_progress: {progress}");
    let router = events::app()
        .base_path_nested(base)
        .package_dir(pkg_dir())
        .security(Security::new().csp(Csp::new()))
        .route("/requests", move |_| async move {
            document(view! { <Requests path=path.to_owned() progress=progress/> })
        })
        .into_router();
    let router = if base.is_empty() {
        router.nest("/api", api())
    } else {
        // Only below the base path: a request without it finds nothing.
        router.nest(&format!("{base}/api"), api())
    };
    let router = router.route("/favicon.ico", get(async || StatusCode::NO_CONTENT));
    let server = TestServer::start(change(router)).await;
    let page = Page::open().await;
    page.run_before_load(CLOCK).await;
    page.goto(&server.url(&format!("{base}/requests"))).await;
    island_ready(&page, "requests").await;
    (server, page)
}

pub(super) async fn text_is(page: &Page, id: &str, text: &str) {
    let text = serde_json::Value::from(text);
    page.wait_for(
        &format!("{text} in #{id}"),
        &format!("document.getElementById('{id}')?.textContent === {text}"),
    )
    .await;
}

/// Clicks and waits for the end of the write.
async fn error_after(page: &Page, button: &str) -> String {
    page.click(&format!("#{button}")).await;
    page.wait_for(
        "an error",
        "document.getElementById('running').textContent === 'false' \
         && document.getElementById('error').textContent !== 'None'",
    )
    .await;
    let error = page.eval("document.getElementById('error').textContent");
    error.await.as_str().unwrap().to_owned()
}

/// The browser writes this line for each status of 400 and more.
pub(super) const FAILED: &str = "Failed to load resource";

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_five_methods_send_the_headers_and_the_json_of_the_app() {
    for progress in BOTH_WAYS {
        let (_server, page) = open("", "/api/echo", progress).await;
        let json = r#"type=application/json body={"name":"茶","count":2}"#;
        for (button, answer) in [
            ("get", "200 GET /echo app=yes type=- body=".to_owned()),
            ("post", format!("200 POST /echo app=yes {json}")),
            ("put", format!("200 PUT /echo app=yes {json}")),
            ("patch", format!("200 PATCH /echo app=yes {json}")),
            ("delete", "200 DELETE /echo app=yes type=- body=".to_owned()),
            (
                "typed",
                "200 POST /echo app=yes type=application/vnd.app+json \
             body={\"name\":\"茶\",\"count\":2}"
                    .to_owned(),
            ),
        ] {
            page.click(&format!("#{button}")).await;
            text_is(&page, "value", &answer).await;
        }
        let used = page
            .eval(
                "[...new Set(performance.getEntriesByType('resource')\
               .filter(entry => entry.name.endsWith('/api/echo'))\
               .map(entry => entry.initiatorType))].join()",
            )
            .await;
        assert_eq!(used, if progress { "xmlhttprequest" } else { "fetch" });
        clean(&page, &[]).await;
    }
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_request_goes_below_the_base_path() {
    for progress in BOTH_WAYS {
        let (server, page) = open("/base", "/api/echo", progress).await;
        page.click("#get").await;
        text_is(&page, "value", "200 GET /echo app=yes type=- body=").await;
        let asked = page.requests().last().unwrap().url.clone();
        assert_eq!(asked, server.url("/base/api/echo"));
        clean(&page, &[]).await;
    }
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn an_answer_can_be_empty_or_json_and_a_redirect_is_followed() {
    for progress in BOTH_WAYS {
        let (_server, page) = open("", "/api/empty", progress).await;
        page.click("#delete").await;
        text_is(&page, "value", "204 ").await;
        let error = error_after(&page, "decode").await;
        assert!(error.starts_with("Some(Failed(Decode("), "{error}");
        clean(&page, &[]).await;

        let (_server, page) = open("", "/api/order", progress).await;
        page.click("#decode").await;
        text_is(&page, "value", "2 茶").await;

        let (_server, page) = open("", "/api/moved", progress).await;
        page.click("#get").await;
        text_is(&page, "value", "200 GET /echo app=yes type=- body=").await;
        clean(&page, &[]).await;
    }
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn an_error_keeps_the_status_the_body_and_retry_after() {
    for progress in BOTH_WAYS {
        let body = r#"body: "{\"message\":\"full\"}""#;
        let (_server, page) = open("", "/api/busy", progress).await;
        assert_eq!(
            error_after(&page, "post").await,
            format!("Some(Failed(Status {{ status: 429, {body}, retry_after: Some(7s) }}))")
        );
        assert_eq!(page.posts().len(), 1, "never sent twice");
        clean(&page, &[FAILED]).await;

        let (_server, page) = open("", "/api/over", progress).await;
        assert_eq!(
            error_after(&page, "get").await,
            format!("Some(Failed(Status {{ status: 429, {body}, retry_after: Some(0ns) }}))")
        );

        let (_server, page) = open("", "/api/plain", progress).await;
        assert_eq!(
            error_after(&page, "get").await,
            "Some(Failed(Status { status: 502, body: \"down\", retry_after: None }))"
        );
    }
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn retry_after_as_a_date_counts_from_the_clock_of_the_browser() {
    for progress in BOTH_WAYS {
        let (_server, page) = open("", "/api/later", progress).await;
        let error = error_after(&page, "get").await;
        let left = error
            .split("retry_after: Some(")
            .nth(1)
            .and_then(|rest| rest.split(['.', 's']).next())
            .and_then(|seconds| seconds.parse::<f64>().ok())
            .unwrap_or_else(|| panic!("{error}"));
        let wanted = page
            .eval("(Date.UTC(2099, 11, 31, 23, 59, 59) - Date.now()) / 1000")
            .await;
        let wanted = wanted.as_f64().unwrap();
        assert!((wanted - left).abs() <= 1.0, "{left} and not {wanted}");
    }
}

/// The text of Firefox for a `fetch` without an answer.
const FIREFOX_LOST: &str = "NetworkError when attempting to fetch resource.";

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_lost_connection_and_a_request_that_is_not_valid_are_network_errors() {
    for progress in BOTH_WAYS {
        let (_server, page) = open("", "/api/echo", progress).await;
        page.on_post(PostRule::Fail);
        let error = error_after(&page, "post").await;
        // Without progress the text is the one of the browser.
        let (lost, no_body) = if progress {
            ("the browser gives no reason", "a GET has no body")
        } else if firefox() {
            (FIREFOX_LOST, "HEAD or GET Request cannot have a body")
        } else {
            ("Failed to fetch", "GET/HEAD")
        };
        assert_eq!(error, format!("Some(Failed(Network(\"{lost}\")))"));
        let sent = page.requests().len();
        page.click("#cancel").await;
        page.on_post(PostRule::Send);
        page.click("#get").await;
        text_is(&page, "error", "None").await;
        let bad_name = if firefox() {
            "invalid header name"
        } else {
            "Invalid name"
        };
        for (button, problem) in [("invalid", bad_name), ("body", no_body)] {
            let error = error_after(&page, button).await;
            assert!(error.starts_with("Some(Failed(Network("), "{error}");
            assert!(error.contains(problem), "{error}");
            page.click("#get").await;
            text_is(&page, "error", "None").await;
            text_is(&page, "running", "false").await;
        }
        assert_eq!(page.requests().len(), sent + 3, "only the gets were sent");
        clean(&page, &[FAILED]).await;
    }
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_server_function_says_why_there_is_no_answer() {
    let (_server, page) = open("", "/api/echo", false).await;
    let path = "/_weave/fn/double";
    page.on_path(path, PostRule::Fail);
    page.click("#double").await;
    let error = |status: u16, message: &str| {
        format!("None Some(Failed(ServerFnError {{ status: {status}, message: \"{message}\" }}))")
    };
    let reason = if firefox() {
        FIREFOX_LOST
    } else {
        "Failed to fetch"
    };
    let lost = error(500, &format!("network error: {reason}"));
    text_is(&page, "doubled", &lost).await;
    // A proxy answers, and not the app.
    page.on_path(
        path,
        PostRule::Answer {
            status: 502,
            body: "down".to_owned(),
        },
    );
    page.click("#double").await;
    text_is(&page, "doubled", &error(502, "down")).await;
    clean(&page, &[FAILED]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_server_function_whose_answer_breaks_in_its_body_is_an_error() {
    let (_server, page) = open_with("", "/api/echo", false, |router| {
        router.layer(axum::middleware::from_fn(
            async |request: Request, next: axum::middleware::Next| {
                if request.uri().path() == "/_weave/fn/double" {
                    return broken().into_response();
                }
                next.run(request).await
            },
        ))
    })
    .await;
    page.click("#double").await;
    page.wait_for(
        "a network error",
        "document.getElementById('doubled').textContent.includes('network error: ')",
    )
    .await;
    clean(&page, &[FAILED]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_cancel_after_a_redirect_is_one_cancelled_request() {
    for progress in BOTH_WAYS {
        let (server, page) = open("", "/api/moved", progress).await;
        page.on_path("/api/echo", PostRule::Hold);
        page.click("#get").await;
        page.wait_for_requests("/api/echo", 1).await;
        page.click("#cancel").await;
        // Firefox keeps the request of a `fetch` that followed a redirect
        // open when the page aborts it (ADR 0029). The island is done with it.
        if firefox() && !progress {
            text_is(&page, "running", "false").await;
            assert!(page.cancelled().is_empty(), "{}", page.describe().await);
            continue;
        }
        page.wait_for_cancelled(1).await;
        let cancelled = page.cancelled();
        assert_eq!(cancelled.len(), 1);
        assert_eq!(cancelled[0].url, server.url("/api/echo"));
    }
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_cancel_aborts_the_request_of_each_method() {
    for progress in BOTH_WAYS {
        let (server, page) = open("", "/api/echo", progress).await;
        page.on_path("/api/echo", PostRule::Hold);
        for (at, button) in ["get", "post", "put", "patch", "delete"]
            .into_iter()
            .enumerate()
        {
            page.click(&format!("#{button}")).await;
            text_is(&page, "running", "true").await;
            page.wait_for_requests("/api/echo", at + 1).await;
            assert_eq!(page.cancelled().len(), at, "{button}");
            page.click("#cancel").await;
            page.wait_for_cancelled(at + 1).await;
            let cancelled = page.cancelled().pop().unwrap();
            assert_eq!(cancelled.method, button.to_uppercase());
            assert_eq!(cancelled.url, server.url("/api/echo"));
            text_is(&page, "running", "false").await;
            text_is(&page, "error", "None").await;
        }
        clean(&page, &[]).await;
    }
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_request_after_the_cancel_is_not_sent() {
    for progress in BOTH_WAYS {
        let (server, page) = open("", "/api/echo", progress).await;
        page.click("#late").await;
        text_is(&page, "running", "false").await;
        page.click("#get").await;
        text_is(&page, "value", "200 GET /echo app=yes type=- body=").await;
        let mut sent = page.requests();
        sent.retain(|request| request.url == server.url("/api/echo"));
        let methods: Vec<_> = sent.iter().map(|request| &request.method).collect();
        assert_eq!(methods, ["GET"]);
        clean(&page, &[]).await;
    }
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_cancel_does_not_reach_a_request_of_the_call_that_is_over() {
    // Only `XMLHttpRequest` has an `abort` for each request.
    let (_server, page) = open("", "/api/echo", true).await;
    page.eval(
        "window.__aborts = 0; const abort = XMLHttpRequest.prototype.abort; \
         XMLHttpRequest.prototype.abort = function () { \
             window.__aborts += 1; return abort.call(this); }; 0",
    )
    .await;
    page.on_path("/api/echo", PostRule::Hold);
    page.click("#twice").await;
    page.wait_for_requests("/api/echo", 1).await;
    page.click("#cancel").await;
    page.wait_for_cancelled(1).await;
    page.expect("one abort", "window.__aborts === 1").await;
    clean(&page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn an_answer_that_the_browser_cannot_hold_is_a_network_error() {
    let (_server, page) = open("", "/api/echo", true).await;
    // What `XMLHttpRequest` gives when there is no memory for the body.
    page.eval(
        "Object.defineProperty(XMLHttpRequest.prototype, 'response', { get: () => null }), 0",
    )
    .await;
    let error = error_after(&page, "get").await;
    assert_eq!(
        error,
        "Some(Failed(Network(\"the browser cannot hold the answer\")))"
    );
    clean(&page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn another_key_and_a_time_limit_abort_the_request() {
    for progress in BOTH_WAYS {
        let (server, page) = open("", "/api/echo", progress).await;
        page.on_path("/api/echo", PostRule::Hold);
        page.click("#next").await;
        page.wait_for_requests("/api/echo", 1).await;
        page.click("#next").await;
        page.wait_for_cancelled(1).await;
        assert_eq!(page.cancelled()[0].url, server.url("/api/echo?item=1"));
        page.wait_for_requests("/api/echo", 2).await;
        page.eval("__clock.advance(30000)").await;
        page.wait_for_cancelled(2).await;
        assert_eq!(page.cancelled()[1].url, server.url("/api/echo?item=2"));
        text_is(&page, "item", "None Some(TimedOut)").await;
        clean(&page, &[]).await;
    }
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_server_function_whose_future_is_dropped_is_aborted() {
    let (_server, page) = open("/base", "/api/echo", false).await;
    let path = "/base/_weave/fn/double";
    page.on_path(path, PostRule::Hold);
    page.click("#double").await;
    page.wait_for_requests(path, 1).await;
    page.click("#double").await;
    page.wait_for_cancelled(1).await;
    assert_eq!(page.cancelled()[0].body.as_deref(), Some(r#"{"number":1}"#));
    page.wait_for_requests(path, 2).await;
    page.release_requests();
    text_is(&page, "doubled", "Some(4) None").await;
    assert_eq!(page.cancelled().len(), 1, "an answer is no abort");
    page.click("#huge").await;
    text_is(
        &page,
        "doubled",
        "None Some(Failed(ServerFnError { status: 422, message: \"too large\" }))",
    )
    .await;
    clean(&page, &[FAILED]).await;
}
