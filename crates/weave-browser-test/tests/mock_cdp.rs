//! Deterministic, zero-Chromium tests for `TestServer`, `Chromium`, `DevTools`,
//! and `Page` using a local in-process mock CDP WebSocket server.

use std::os::unix::fs::PermissionsExt as _;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::routing::get;
use futures_util::{SinkExt as _, StreamExt as _};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;
use weave_browser_test::{Page, PostRule, TestServer};

/// Scripted behavior for the mock CDP server.
#[derive(Default)]
struct MockState {
    commands: Vec<(String, Value)>,
    marked: bool,
    fail_next_eval: bool,
    move_once: bool,
    missing_click: bool,
    nav_error: Option<String>,
    return_cdp_error_for: Option<String>,
    /// An event that the page sends after the answer to an input, and before the
    /// one to the next expression.
    late: Option<Value>,
    input_is_done: bool,
}

struct MockCdp {
    ws_url: String,
    state: Arc<Mutex<MockState>>,
    push_tx: mpsc::UnboundedSender<Message>,
    task: tokio::task::JoinHandle<()>,
}

impl MockCdp {
    async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let ws_url = format!("ws://{addr}/devtools/browser/mock");
        let state = Arc::new(Mutex::new(MockState::default()));
        let (push_tx, mut push_rx) = mpsc::unbounded_channel::<Message>();
        let state_bg = Arc::clone(&state);

        let task = tokio::spawn(async move {
            let Ok((stream, _)) = listener.accept().await else {
                return;
            };
            let Ok(mut ws) = tokio_tungstenite::accept_async(stream).await else {
                return;
            };
            loop {
                tokio::select! {
                    Some(msg) = push_rx.recv() => {
                        if ws.send(msg).await.is_err() {
                            break;
                        }
                    }
                    incoming = ws.next() => {
                        let text = match incoming {
                            Some(Ok(Message::Text(text))) => text,
                            Some(Ok(_)) => continue,
                            _ => break,
                        };
                        let Ok(req) = serde_json::from_str::<Value>(&text) else {
                            continue;
                        };
                        let id = req["id"].as_u64().unwrap_or(0);
                        let method = req["method"].as_str().unwrap_or("").to_owned();
                        let params = req["params"].clone();

                        let late = {
                            let mut st = state_bg.lock().unwrap();
                            st.input_is_done |= ["mouseReleased", "keyUp"]
                                .iter()
                                .any(|kind| params["type"] == *kind);
                            if st.input_is_done && method == "Runtime.evaluate" {
                                st.late.take()
                            } else {
                                None
                            }
                        };
                        if let Some(event) = late
                            && ws.send(Message::text(event.to_string())).await.is_err()
                        {
                            break;
                        }
                        let reply = {
                            let mut st = state_bg.lock().unwrap();
                            st.commands.push((method.clone(), params.clone()));
                            if st.return_cdp_error_for.as_deref() == Some(method.as_str()) {
                                st.return_cdp_error_for = None;
                                json!({ "id": id, "error": { "code": -32000, "message": "mock cdp error" } })
                            } else {
                                let result = handle_method(&method, &params, &mut st);
                                json!({ "id": id, "result": result })
                            }
                        };
                        if ws.send(Message::text(reply.to_string())).await.is_err() {
                            break;
                        }
                    }
                }
            }
        });

        Self {
            ws_url,
            state,
            push_tx,
            task,
        }
    }

    fn push_event(&self, event: Value) {
        let _ = self.push_tx.send(Message::text(event.to_string()));
    }
}

impl Drop for MockCdp {
    fn drop(&mut self) {
        self.task.abort();
    }
}

fn handle_method(method: &str, params: &Value, st: &mut MockState) -> Value {
    match method {
        "Target.getTargets" => json!({
            "targetInfos": [{ "targetId": "tab-1", "type": "page" }]
        }),
        "Target.attachToTarget" => json!({ "sessionId": "sess-1" }),
        "Page.navigate" | "Page.reload" => {
            if let Some(err) = st.nav_error.take() {
                json!({ "errorText": err })
            } else {
                st.marked = false;
                json!({ "frameId": "frame-1" })
            }
        }
        "Runtime.evaluate" => {
            if st.fail_next_eval {
                st.fail_next_eval = false;
                return json!({
                    "exceptionDetails": {
                        "exception": { "description": "ReferenceError: boom" }
                    }
                });
            }
            let expr = params["expression"].as_str().unwrap_or("");
            if expr == "window.__weaveMark = true" {
                st.marked = true;
                json!({ "result": { "value": true } })
            } else if expr == "window.__weaveMark === true" {
                json!({ "result": { "value": st.marked } })
            } else if expr.contains("getBoundingClientRect") {
                if st.missing_click {
                    st.missing_click = false;
                    json!({ "result": { "value": Value::Null } })
                } else if std::mem::take(&mut st.move_once) {
                    json!({ "result": { "value": [4.0, 2.0] } })
                } else {
                    json!({ "result": { "value": [42.0, 24.0] } })
                }
            } else if expr.starts_with("location.href") {
                json!({ "result": { "value": "http://127.0.0.1/mock\n<html><body>ok</body></html>" } })
            } else if expr == "Boolean(false)" {
                json!({ "result": { "value": false } })
            } else if expr.starts_with("Boolean(") {
                json!({ "result": { "value": true } })
            } else {
                json!({ "result": { "value": "ok" } })
            }
        }
        _ => json!({}),
    }
}

#[tokio::test]
async fn test_server_serves_routes_and_stops_on_drop() {
    let router = Router::new().route("/ping", get(|| async { "pong" }));
    let server = TestServer::start(router).await;
    let url = server.url("/ping");
    let addr = url
        .strip_prefix("http://")
        .unwrap()
        .strip_suffix("/ping")
        .unwrap();

    let mut stream = TcpStream::connect(addr).await.unwrap();
    stream
        .write_all(b"GET /ping HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
        .await
        .unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).await.unwrap();
    assert!(response.contains("200 OK"), "{response}");
    assert!(response.ends_with("pong"), "{response}");

    drop(server);
}

/// A rule for a path is for each method, comes before the rule for posts, and
/// ends with the release. A cancelled request is told from one that failed.
async fn each_method_can_be_held(page: &Page, cdp: &MockCdp) {
    let ask_again = |id: &str, network: &str, method: &str, url: &str| {
        cdp.push_event(json!({
            "method": "Fetch.requestPaused",
            "sessionId": "sess-1",
            "params": {
                "requestId": id,
                "networkId": network,
                "resourceType": "Fetch",
                "request": { "method": method, "url": url, "headers": {} }
            }
        }));
    };
    let ask = |id: &str, method: &str, url: &str| {
        ask_again(id, &format!("net-{id}"), method, url);
    };
    page.on_path("/tasks", PostRule::Fail);
    page.on_path("/tasks", PostRule::Hold);
    ask("path-get", "GET", "http://127.0.0.1/tasks?a=1#b");
    ask("path-post", "POST", "http://127.0.0.1/tasks");
    page.wait_for_requests("/tasks", 2).await;
    ask("path-other", "DELETE", "http://127.0.0.1/tasks/1");
    page.wait_for_requests("/tasks/1", 1).await;
    for (id, cancelled) in [("path-get", true), ("path-other", false)] {
        cdp.push_event(json!({
            "method": "Network.loadingFailed",
            "params": { "requestId": format!("net-{id}"), "canceled": cancelled }
        }));
    }
    page.wait_for_cancelled(1).await;
    let cancelled = page.cancelled();
    assert_eq!(cancelled.len(), 1);
    assert_eq!(cancelled[0].method, "GET");
    let lines = page.describe().await;
    assert!(
        lines.contains("GET http://127.0.0.1/tasks?a=1#b (cancelled)"),
        "{lines}"
    );
    assert!(
        lines.contains("DELETE http://127.0.0.1/tasks/1 (failed)"),
        "{lines}"
    );

    page.release_requests();
    ask("path-later", "PATCH", "http://127.0.0.1/tasks");
    page.wait_for_requests("/tasks", 3).await;

    // Two requests with one network id: the first one was redirected.
    ask_again(
        "path-hop",
        "net-path-later",
        "PATCH",
        "http://127.0.0.1/tasks/2",
    );
    page.wait_for_requests("/tasks/2", 1).await;
    cdp.push_event(json!({
        "method": "Network.loadingFailed",
        "params": { "requestId": "net-path-later", "canceled": true }
    }));
    page.wait_for_cancelled(2).await;
    let cancelled = page.cancelled();
    assert_eq!(cancelled.len(), 2);
    assert_eq!(cancelled[1].url, "http://127.0.0.1/tasks/2");
}

/// Chromium can answer an input before the console has what the input caused.
async fn the_console_has_what_an_input_caused(page: &Page, cdp: &MockCdp) {
    for input in ["click", "press"] {
        {
            let mut state = cdp.state.lock().unwrap();
            state.input_is_done = false;
            state.late = Some(json!({
                "method": "Runtime.exceptionThrown",
                "params": { "exceptionDetails": {
                    "text": "Uncaught",
                    "exception": { "description": format!("Error: {input}") }
                } }
            }));
        }
        match input {
            "click" => page.click("#submit").await,
            _ => page.press("Enter").await,
        }
        let line = format!("exception: Uncaught Error: {input}");
        assert!(page.console().contains(&line), "{:?}", page.console());
    }
}

/// Chromium can tell of a request with a body after the one that follows it. The
/// second part of the id counts the requests of the page.
async fn the_requests_are_in_the_order_of_their_numbers(page: &Page, cdp: &MockCdp) {
    let before = page.requests().len();
    // The request 7.9 is redirected, and 8.1 is one of another page.
    for id in ["7.8", "7.10", "7.9", "7.9", "7.11", "8.1", "7.12"] {
        cdp.push_event(json!({
            "method": "Fetch.requestPaused",
            "sessionId": "sess-1",
            "params": {
                "requestId": format!("order-{id}"),
                "networkId": id,
                "resourceType": "Fetch",
                "request": { "method": "GET", "url": format!("http://127.0.0.1/order?{id}"), "headers": {} }
            }
        }));
    }
    page.wait_for_requests("/order", 7).await;
    let sent: Vec<String> = page.requests()[before..]
        .iter()
        .map(|request| request.url.split('?').next_back().unwrap().to_owned())
        .collect();
    assert_eq!(sent, ["7.8", "7.9", "7.10", "7.9", "7.11", "8.1", "7.12"]);
}

/// A screenshot costs time and work for each click. It is only for a page whose
/// callbacks do not run.
async fn only_a_click_without_javascript_takes_a_screenshot() {
    // A mock browser takes one connection.
    let cdp = MockCdp::start().await;
    std::fs::write("ws-url", &cdp.ws_url).unwrap();
    let page = Page::open().await;
    for scripts in [true, false] {
        if !scripts {
            page.disable_javascript().await;
        }
        cdp.state.lock().unwrap().commands.clear();
        page.click("#submit").await;
        page.type_into("#name", "weave").await;
        let st = cdp.state.lock().unwrap();
        let mut signs = Vec::new();
        for (method, params) in &st.commands {
            let expression = params["expression"].as_str().unwrap_or_default();
            if method == "Page.captureScreenshot" {
                signs.push("screenshot");
            } else if expression.contains("requestAnimationFrame") {
                signs.push("frames");
            } else if params["type"] == "mousePressed" {
                signs.push("click");
            }
        }
        let sign = if scripts { "frames" } else { "screenshot" };
        assert_eq!(signs, [sign, "click", sign, "click"], "scripts: {scripts}");
    }
}

#[tokio::test]
async fn full_page_and_devtools_lifecycle_against_mock_cdp() {
    // The browser path belongs to this test. Never change the process environment
    // while another test or the WebSocket reader could be using it.
    const CHILD: &str = "WEAVE_CDP_MOCK_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let dir = std::env::temp_dir().join(format!("weave-cdp-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let script = dir.join("chromium");
        std::fs::write(
            &script,
            r#"#!/bin/sh
echo 'starting mock chromium' >&2
echo "DevTools listening on $(cat ws-url)" >&2
echo 'other browser output' >&2
exec sleep 60
"#,
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700)).unwrap();
        let out = Command::new(std::env::current_exe().unwrap())
            .current_dir(&dir)
            .env(CHILD, "1")
            .env("WEAVE_CHROMIUM", &script)
            .args([
                "--exact",
                "full_page_and_devtools_lifecycle_against_mock_cdp",
            ])
            .output()
            .unwrap();
        std::fs::remove_dir_all(dir).unwrap();
        assert!(out.status.success(), "{out:?}");
        assert!(String::from_utf8_lossy(&out.stdout).contains("1 passed"));
        return;
    }

    only_a_click_without_javascript_takes_a_screenshot().await;

    let cdp = MockCdp::start().await;
    std::fs::write("ws-url", &cdp.ws_url).unwrap();
    let mut page = Page::open().await;
    page.set_viewport(780, 450).await;

    // Navigation, reload, mark_window, disable_javascript.
    page.disable_javascript().await;
    page.mark_window().await;
    assert!(page.window_is_marked().await);
    page.goto("http://127.0.0.1/home").await;
    assert!(!page.window_is_marked().await);
    page.reload().await;

    // Click, press, type_into, eval, wait_for, expect, ensure.
    cdp.state.lock().unwrap().move_once = true;
    page.click("#submit").await;
    {
        let st = cdp.state.lock().unwrap();
        assert!(st.commands.iter().any(|(k,v)| k == "Emulation.setDeviceMetricsOverride"
            && v == &json!({"width":780,"height":450,"deviceScaleFactor":1,"mobile":false})));
        let clicks = st
            .commands
            .iter()
            .filter(|(k, _)| k == "Input.dispatchMouseEvent")
            .map(|(_, v)| (&v["type"], &v["x"], &v["y"]))
            .collect::<Vec<_>>();
        assert_eq!(clicks.len(), 2);
        assert_eq!(clicks[0].0, "mousePressed");
        assert_eq!(clicks[1].0, "mouseReleased");
        for (_, x, y) in clicks {
            assert_eq!((x.as_f64(), y.as_f64()), (Some(42.), Some(24.)));
        }
    }
    page.timeout = Duration::from_millis(60);
    page.press("Enter").await;
    page.type_into("#name", "weave").await;
    assert_eq!(page.eval("1 + 1").await, json!("ok"));
    page.wait_for("ready", "true").await;
    page.expect("truthy", "true").await;
    page.ensure(true, "holds").await;

    // Non-text WebSocket frame is ignored cleanly.
    let _ = cdp.push_tx.send(Message::Ping(vec![1, 2, 3].into()));

    // Push DevTools events covering document status, console, exceptions, logs, CSP.
    cdp.push_event(json!({
        "method": "Network.responseReceived",
        "params": { "type": "Document", "response": { "status": 200 } }
    }));
    cdp.push_event(json!({
        "method": "Network.responseReceived",
        "params": { "type": "Image", "response": { "status": 404 } }
    }));
    cdp.push_event(json!({
        "method": "Audits.issueAdded",
        "params": { "issue": { "code": "CookieIssue" } }
    }));
    cdp.push_event(json!({
        "method": "Runtime.consoleAPICalled",
        "params": {
            "type": "log",
            "args": [
                { "value": "hello" },
                { "value": null, "description": "Window" },
                { "value": 42 }
            ]
        }
    }));
    cdp.push_event(json!({
        "method": "Runtime.exceptionThrown",
        "params": {
            "exceptionDetails": {
                "text": "Uncaught",
                "exception": { "description": "Error: bad" }
            }
        }
    }));
    cdp.push_event(json!({
        "method": "Log.entryAdded",
        "params": { "entry": { "level": "error", "text": "failed", "url": "/app.js" } }
    }));
    cdp.push_event(json!({
        "method": "Audits.issueAdded",
        "params": {
            "issue": {
                "code": "ContentSecurityPolicyIssue",
                "details": {
                    "contentSecurityPolicyIssueDetails": {
                        "violatedDirective": "script-src",
                        "blockedURL": "https://evil.example/x.js"
                    }
                }
            }
        }
    }));
    // Unknown event is ignored.
    cdp.push_event(json!({ "method": "Page.frameNavigated", "params": {} }));

    // Exercise Fetch.requestPaused under GET + all 4 PostRule variants.
    cdp.push_event(json!({
        "method": "Fetch.requestPaused",
        "sessionId": "sess-1",
        "params": {
            "requestId": "req-get",
            "resourceType": "Document",
            "request": {
                "method": "GET",
                "url": "http://127.0.0.1/",
                "headers": { "X-Test": "yes" }
            }
        }
    }));

    page.on_post(PostRule::Send);
    cdp.push_event(json!({
        "method": "Fetch.requestPaused",
        "sessionId": "sess-1",
        "params": {
            "requestId": "req-post-send",
            "resourceType": "XHR",
            "request": {
                "method": "POST",
                "url": "http://127.0.0.1/api",
                "postData": "a=1",
                "headers": { "Content-Type": "text/plain" }
            }
        }
    }));

    page.wait_for_posts(1).await;
    page.on_post(PostRule::Hold);
    cdp.push_event(json!({
        "method": "Fetch.requestPaused",
        "sessionId": "sess-1",
        "params": {
            "requestId": "req-post-hold",
            "resourceType": "Fetch",
            "request": { "method": "POST", "url": "http://127.0.0.1/hold", "headers": {} }
        }
    }));

    page.wait_for_posts(2).await;
    page.on_post(PostRule::Fail);
    cdp.push_event(json!({
        "method": "Fetch.requestPaused",
        "sessionId": "sess-1",
        "params": {
            "requestId": "req-post-fail",
            "resourceType": "Fetch",
            "request": { "method": "POST", "url": "http://127.0.0.1/fail", "headers": {} }
        }
    }));

    page.wait_for_posts(3).await;
    page.on_post(PostRule::Answer {
        status: 500,
        body: "<p>oops</p>".to_owned(),
    });
    cdp.push_event(json!({
        "method": "Fetch.requestPaused",
        "sessionId": "sess-1",
        "params": {
            "requestId": "req-post-answer",
            "resourceType": "Fetch",
            "request": { "method": "POST", "url": "http://127.0.0.1/answer", "headers": {} }
        }
    }));

    page.wait_for_posts(4).await;
    page.wait_for_violation().await;
    page.release_posts();
    each_method_can_be_held(&page, &cdp).await;

    assert_eq!(page.status(), Some(200));
    assert_eq!(page.requests().len(), 10);
    assert_eq!(page.requests()[0].header("x-test"), Some("yes"));
    assert_eq!(page.posts().len(), 5);
    assert_eq!(page.console().len(), 3);
    assert_eq!(
        page.violations(),
        vec!["script-src blocked https://evil.example/x.js"]
    );

    let desc = page.describe().await;
    assert!(desc.contains("status: Some(200)"), "{desc}");
    let commands = cdp.state.lock().unwrap().commands.clone();
    for (request, expected) in [
        ("req-get", "Fetch.continueRequest"),
        ("req-post-send", "Fetch.continueRequest"),
        ("req-post-hold", "Fetch.continueRequest"),
        ("req-post-fail", "Fetch.failRequest"),
        ("req-post-answer", "Fetch.fulfillRequest"),
        ("path-get", "Fetch.continueRequest"),
        ("path-post", "Fetch.continueRequest"),
        ("path-other", "Fetch.continueRequest"),
        ("path-later", "Fetch.continueRequest"),
        ("path-hop", "Fetch.continueRequest"),
    ] {
        let matches = commands
            .iter()
            .filter(|(_, p)| p["requestId"] == request)
            .map(|(method, _)| method.as_str())
            .collect::<Vec<_>>();
        assert_eq!(matches, [expected], "{request}");
    }

    the_requests_are_in_the_order_of_their_numbers(&page, &cdp).await;
    the_console_has_what_an_input_caused(&page, &cdp).await;

    cdp.state.lock().unwrap().fail_next_eval = true;
    assert!(
        page.describe()
            .await
            .contains("the page cannot be read: ReferenceError: boom")
    );
    cdp.task.abort();
    let desc = tokio::time::timeout(Duration::from_secs(2), page.describe())
        .await
        .unwrap();
    assert!(desc.contains("the DevTools socket closed"), "{desc}");

    // Test failure paths using catch-panic via spawned task on fresh MockCdp instances:
    drop(page);
    drop(cdp);
    for case in [
        "Target.getTargets",
        "Target.attachToTarget",
        "click_timeout",
        "eval_exception",
        "missing_click",
        "nav_error",
        "cdp_error",
        "expect_false",
        "ensure_false",
        "wait_for_timeout",
        "wait_for_posts_timeout",
        "wait_for_violation_timeout",
    ] {
        let cdp = MockCdp::start().await;
        std::fs::write("ws-url", &cdp.ws_url).unwrap();
        if case.starts_with("Target.") {
            cdp.state.lock().unwrap().return_cdp_error_for = Some(case.to_owned());
        }
        let state = Arc::clone(&cdp.state);
        let handle = tokio::spawn(async move {
            let mut p = Page::open().await;
            p.timeout = Duration::from_millis(25);
            match case {
                "click_timeout" => {
                    p.timeout = Duration::ZERO;
                    p.click("#moving").await;
                }
                "eval_exception" => {
                    state.lock().unwrap().fail_next_eval = true;
                    let _ = p.eval("bad()").await;
                }
                "missing_click" => {
                    state.lock().unwrap().missing_click = true;
                    p.click("#missing").await;
                }
                "nav_error" => {
                    state.lock().unwrap().nav_error = Some("net::ERR_FAILED".into());
                    p.goto("http://127.0.0.1/fail").await;
                }
                "cdp_error" => {
                    state.lock().unwrap().return_cdp_error_for =
                        Some("Emulation.setScriptExecutionDisabled".into());
                    p.disable_javascript().await;
                }
                "expect_false" => p.expect("false", "false").await,
                "ensure_false" => p.ensure(false, "nope").await,
                "wait_for_timeout" => p.wait_for("never", "false").await,
                "wait_for_posts_timeout" => p.wait_for_posts(1).await,
                "wait_for_violation_timeout" => p.wait_for_violation().await,
                _ => unreachable!(),
            }
        });
        let failure = handle
            .await
            .expect_err("the simulated failure must reach the caller");
        let payload = failure.into_panic();
        let message = payload
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| payload.downcast_ref::<&str>().copied())
            .unwrap();
        let expected = match case {
            "eval_exception" => "ReferenceError: boom",
            "missing_click" | "click_timeout" => "no stable target",
            "nav_error" => "net::ERR_FAILED",
            "cdp_error" => "Emulation.setScriptExecutionDisabled",
            "expect_false" => "expected false",
            "ensure_false" => "expected nope",
            "wait_for_timeout" => "waited for never",
            "wait_for_posts_timeout" => "waited for 1 posts",
            "wait_for_violation_timeout" => "violation",
            method => method,
        };
        assert!(message.contains(expected), "{case}: {message}");
        drop(cdp);
    }
}

#[tokio::test]
async fn failed_browser_launch_leaves_no_temporary_profile() {
    const CHILD: &str = "WEAVE_FAILED_LAUNCH_CHILD";
    if std::env::var_os(CHILD).is_some() {
        let _page = Page::open().await;
        panic!("a missing or non-executable program started");
    }

    let dir = std::env::temp_dir().join(format!("weave-launch-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let program = dir.join("browser");
    let profiles = dir.join("profiles");
    std::fs::create_dir(&profiles).unwrap();
    for message in ["there is no such file", "cannot start"] {
        if message == "cannot start" {
            std::fs::write(&program, b"not executable").unwrap();
            std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o600)).unwrap();
        }
        let result = Command::new(std::env::current_exe().unwrap())
            .env(CHILD, "1")
            .env("WEAVE_CHROMIUM", &program)
            .env("TMPDIR", &profiles)
            .args([
                "--exact",
                "failed_browser_launch_leaves_no_temporary_profile",
            ])
            .output()
            .unwrap();
        assert!(!result.status.success());
        assert!(
            String::from_utf8_lossy(&result.stdout).contains(message),
            "{result:?}"
        );
    }
    let leftover = std::fs::read_dir(&profiles).unwrap().count();
    std::fs::remove_dir_all(dir).unwrap();
    assert_eq!(leftover, 0, "a failed launch leaked a browser profile");
}
