//! Deterministic, zero-Chromium tests for `TestServer`, `Chromium`, `DevTools`,
//! and `Page` using a local in-process mock CDP WebSocket server.

use std::os::unix::fs::PermissionsExt as _;
use std::path::PathBuf;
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
    missing_click: bool,
    nav_error: Option<String>,
    return_cdp_error_for: Option<String>,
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

fn write_fake_chromium_script(name: &str, ws_url: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "weave-fake-chromium-{name}-{}.sh",
        std::process::id()
    ));
    let script = format!(
        "#!/bin/sh\necho 'starting mock chromium' >&2\necho 'DevTools listening on {ws_url}' >&2\nexec sleep 60\n"
    );
    std::fs::write(&path, script).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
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

#[tokio::test]
async fn full_page_and_devtools_lifecycle_against_mock_cdp() {
    let cdp = MockCdp::start().await;
    let script = write_fake_chromium_script("full", &cdp.ws_url);
    // SAFETY: this test binary runs a single test mutating `WEAVE_CHROMIUM`.
    unsafe {
        std::env::set_var("WEAVE_CHROMIUM", &script);
    }

    let mut page = Page::open().await;
    page.timeout = Duration::from_millis(60);

    // Navigation, reload, mark_window, disable_javascript.
    page.disable_javascript().await;
    page.mark_window().await;
    assert!(page.window_is_marked().await);
    page.goto("http://127.0.0.1/home").await;
    assert!(!page.window_is_marked().await);
    page.reload().await;

    // Click, press, type_into, eval, wait_for, expect, ensure.
    page.click("#submit").await;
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

    assert_eq!(page.status(), Some(200));
    assert_eq!(page.requests().len(), 5);
    assert_eq!(page.requests()[0].header("x-test"), Some("yes"));
    assert_eq!(page.posts().len(), 4);
    assert_eq!(page.console().len(), 3);
    assert_eq!(
        page.violations(),
        vec!["script-src blocked https://evil.example/x.js"]
    );

    let desc = page.describe().await;
    assert!(desc.contains("status: Some(200)"), "{desc}");

    // Exercise panic/error paths in spawned tasks so we cover every failure formatter!
    let err_task = tokio::spawn({
        let cdp_state = Arc::clone(&cdp.state);
        async move {
            let mut p = Page::open().await;
            p.timeout = Duration::from_millis(30);
            cdp_state.lock().unwrap().fail_next_eval = true;
            p.eval("boom()").await;
        }
    });
    // Wait: MockCdp accepts one connection; instead test failure paths directly on `page`
    // via a second MockCdp or dedicated helper below.
    err_task.abort();

    // Test failure paths using catch-panic via spawned task on fresh MockCdp instances:
    drop(page);
    drop(cdp);
    let _ = std::fs::remove_file(&script);

    for case in [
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
        let script = write_fake_chromium_script(case, &cdp.ws_url);
        unsafe {
            std::env::set_var("WEAVE_CHROMIUM", &script);
        }
        let state = Arc::clone(&cdp.state);
        let handle = tokio::spawn(async move {
            let mut p = Page::open().await;
            p.timeout = Duration::from_millis(25);
            match case {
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
        let joined = handle.await;
        assert!(joined.is_err(), "case {case} should have panicked");
        drop(cdp);
        let _ = std::fs::remove_file(&script);
    }
}
