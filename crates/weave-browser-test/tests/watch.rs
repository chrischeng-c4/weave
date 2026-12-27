//! What a server of `TestServer::watch` does with requests and reports. These
//! tests speak HTTP to it themselves and need no browser.

use std::net::SocketAddr;
use std::time::Duration;

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::Request;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use futures_util::{StreamExt, stream};
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::task::JoinHandle;
use weave_browser_test::TestServer;

/// A time in which an answer on the same computer would have come.
const SHORT: Duration = Duration::from_millis(300);

/// A time that no step of these tests needs.
const LONG: Duration = Duration::from_secs(10);

/// An answer with one part, which then stays open.
async fn stream_of_one_part() -> Response {
    let parts = stream::iter([Ok::<_, std::io::Error>(Bytes::from_static(b"first"))])
        .chain(stream::pending());
    Body::from_stream(parts).into_response()
}

async fn boom() -> &'static str {
    panic!("the handler fails")
}

fn router() -> Router {
    Router::new()
        .route("/", get(async || "the page").post(async || "posted"))
        .route("/a", get(async || "a"))
        .route("/stream", get(stream_of_one_part))
        .route("/boom", get(boom))
        .route(
            "/policy",
            get(async || {
                let mut answer = "policy".into_response();
                let headers = answer.headers_mut();
                headers.append(
                    header::CONTENT_SECURITY_POLICY,
                    HeaderValue::from_static("default-src 'none'"),
                );
                headers.append(
                    header::CONTENT_SECURITY_POLICY,
                    HeaderValue::from_static("img-src 'self'; report-uri /theirs"),
                );
                headers.append(
                    header::CONTENT_SECURITY_POLICY_REPORT_ONLY,
                    HeaderValue::from_static("script-src 'none'; report-to x"),
                );
                answer
            }),
        )
        .route(
            "/upgrade",
            get(async |request: Request| {
                tokio::spawn(async move {
                    let upgraded = hyper::upgrade::on(request).await.expect("an upgrade");
                    let mut socket = hyper_util::rt::TokioIo::new(upgraded);
                    let mut part = [0; 4];
                    socket.read_exact(&mut part).await.expect("four bytes");
                    socket.write_all(&part).await.expect("the echo");
                });
                (
                    StatusCode::SWITCHING_PROTOCOLS,
                    [(header::CONNECTION, "upgrade"), (header::UPGRADE, "echo")],
                )
            }),
        )
}

/// The address of a URL such as `http://127.0.0.1:1234/`.
fn address(url: &str) -> String {
    let rest = url.strip_prefix("http://").expect("an http URL");
    rest.split('/').next().expect("an address").to_owned()
}

/// Sends a request on a connection of its own.
async fn send(server: &TestServer, head: &str, body: &str) -> TcpStream {
    let to = address(&server.url("/"));
    let mut socket = TcpStream::connect(&to).await.expect("a connection");
    let request = format!(
        "{head} HTTP/1.1\r\nHost: {to}\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    socket.write_all(request.as_bytes()).await.expect("sent");
    socket
}

/// All that comes until the server closes the connection.
async fn rest(mut socket: TcpStream) -> String {
    let mut answer = Vec::new();
    tokio::time::timeout(LONG, socket.read_to_end(&mut answer))
        .await
        .expect("the server closes the connection")
        .expect("no error");
    String::from_utf8_lossy(&answer).into_owned()
}

/// Reads until the text is there.
async fn read_until(socket: &mut TcpStream, text: &str) -> String {
    let mut all = String::new();
    let mut part = [0; 1024];
    while !all.contains(text) {
        let read = tokio::time::timeout(LONG, socket.read(&mut part))
            .await
            .expect("a part")
            .expect("no error");
        assert_ne!(read, 0, "the connection ended: {all}");
        all.push_str(&String::from_utf8_lossy(&part[..read]));
    }
    all
}

async fn get_path(server: &TestServer, path: &str) -> String {
    rest(send(server, &format!("GET {path}"), "").await).await
}

/// What a method panics with.
async fn failure(action: JoinHandle<()>) -> String {
    let problem = action.await.expect_err("it must panic").into_panic();
    match problem.downcast::<String>() {
        Ok(text) => *text,
        Err(problem) => (*problem.downcast::<&str>().expect("a message")).to_owned(),
    }
}

#[tokio::test]
async fn requests_are_recorded_in_the_order_of_their_arrival() {
    let server = TestServer::watch(router()).await;
    assert!(server.received().is_empty());
    get_path(&server, "/a?page=2&x=%20").await;
    rest(send(&server, "POST /", "text").await).await;
    // A request that no route takes is one too.
    get_path(&server, "/nothing").await;
    let received = server.received();
    let lines: Vec<String> = received
        .iter()
        .map(|sent| format!("{} {}", sent.method, sent.path))
        .collect();
    assert_eq!(lines, ["GET /a?page=2&x=%20", "POST /", "GET /nothing"]);
    assert_eq!(received[1].header("content-length"), Some("4"));
    assert_eq!(received[1].header("Content-Length"), Some("4"));
    assert_eq!(
        received[0].header("host"),
        Some(&*address(&server.url("/")))
    );
    assert_eq!(received[0].header("cookie"), None);
}

/// A browser can send a request again when a connection that it used before
/// closes without an answer. So no connection is used twice, and a cut of a
/// connection is a cut of one request.
#[tokio::test]
async fn each_answer_closes_its_connection() {
    let server = TestServer::watch(router()).await;
    let answer = get_path(&server, "/a").await;
    assert!(
        answer.to_ascii_lowercase().contains("connection: close"),
        "{answer}"
    );
    assert!(answer.ends_with("\r\n\r\na"), "{answer}");
}

#[tokio::test]
async fn an_upgrade_of_a_connection_still_works() {
    let server = TestServer::watch(router()).await;
    let to = address(&server.url("/"));
    let mut socket = TcpStream::connect(&to).await.expect("a connection");
    let request = format!(
        "GET /upgrade HTTP/1.1\r\nHost: {to}\r\nConnection: upgrade\r\nUpgrade: echo\r\n\r\n"
    );
    socket.write_all(request.as_bytes()).await.expect("sent");
    let head = read_until(&mut socket, "\r\n\r\n").await;
    assert!(head.starts_with("HTTP/1.1 101"), "{head}");
    socket.write_all(b"ping").await.expect("sent");
    read_until(&mut socket, "ping").await;
}

#[tokio::test]
async fn a_held_request_waits_for_the_release() {
    let server = TestServer::watch(router()).await;
    server.hold("/a");
    let mut held = send(&server, "GET /a?x=1", "").await;
    let posted = send(&server, "POST /a", "").await;
    server.wait_for_received("/a", 2).await;
    let mut part = [0; 1];
    assert!(
        tokio::time::timeout(SHORT, held.read(&mut part))
            .await
            .is_err(),
        "a held request got an answer"
    );
    // Another path is not held.
    assert!(get_path(&server, "/").await.ends_with("the page"));
    server.release();
    assert!(rest(held).await.ends_with("\r\n\r\na"));
    assert!(rest(posted).await.starts_with("HTTP/1.1 405"));
    // The rule is gone.
    assert!(get_path(&server, "/a").await.ends_with("\r\n\r\na"));
}

#[tokio::test]
async fn a_refused_request_gets_no_answer() {
    let server = TestServer::watch(router()).await;
    server.refuse("/");
    assert_eq!(rest(send(&server, "GET /?q", "").await).await, "");
    assert_eq!(rest(send(&server, "POST /", "text").await).await, "");
    assert!(get_path(&server, "/a").await.ends_with("\r\n\r\na"));
    assert_eq!(server.received().len(), 3, "a refused request is recorded");
    server.release();
    assert!(get_path(&server, "/").await.ends_with("the page"));
}

#[tokio::test]
async fn a_later_rule_for_a_path_replaces_the_one_before() {
    let server = TestServer::watch(router()).await;
    server.hold("/a");
    let held = send(&server, "GET /a", "").await;
    server.wait_for_received("/a", 1).await;
    server.refuse("/a");
    assert_eq!(get_path(&server, "/a").await, "");
    // What is held stays held until the release.
    server.release();
    assert!(rest(held).await.ends_with("\r\n\r\na"));
}

#[tokio::test]
async fn a_cut_ends_an_open_answer_in_the_middle() {
    let server = TestServer::watch(router()).await;
    let mut socket = send(&server, "GET /stream", "").await;
    let start = read_until(&mut socket, "first").await;
    assert!(start.contains("transfer-encoding: chunked"), "{start}");
    assert_eq!(server.cut("/stream"), 1);
    // No last chunk: a browser sees that the answer is not complete.
    let end = rest(socket).await;
    assert!(!end.contains("0\r\n\r\n"), "{end:?}");
}

#[tokio::test]
async fn a_cut_ends_each_open_request_of_the_path_and_no_other() {
    let server = TestServer::watch(router()).await;
    server.hold("/a");
    let held = send(&server, "GET /a", "").await;
    let mut other = send(&server, "GET /stream", "").await;
    read_until(&mut other, "first").await;
    let mut first = send(&server, "GET /stream?n=1", "").await;
    read_until(&mut first, "first").await;
    server.wait_for_received("/a", 1).await;
    assert_eq!(server.cut("/a"), 1);
    assert_eq!(rest(held).await, "");
    assert_eq!(server.cut("/stream"), 2);
    rest(other).await;
    rest(first).await;
}

/// A cut of nothing would let a test pass without a cut.
#[tokio::test]
async fn a_cut_of_nothing_is_a_failure() {
    let server = TestServer::watch(router()).await;
    get_path(&server, "/a").await;
    // The connection of the answer can close a moment after its last byte.
    tokio::time::sleep(SHORT).await;
    let message = failure(tokio::spawn(async move {
        server.cut("/a");
    }))
    .await;
    assert_eq!(message, "no request to /a is open, so nothing can be cut");
}

/// The request of a handler that panics is over, so it is not there to cut.
#[tokio::test]
async fn a_request_of_a_handler_that_panics_is_not_open() {
    let server = TestServer::watch(router()).await;
    assert_eq!(get_path(&server, "/boom").await, "");
    tokio::time::sleep(SHORT).await;
    let message = failure(tokio::spawn(async move {
        server.cut("/boom");
    }))
    .await;
    assert_eq!(
        message,
        "no request to /boom is open, so nothing can be cut"
    );
}

/// A rule for a path with a query would match nothing, and a test that expects
/// no effect of the request would pass.
#[tokio::test]
async fn a_path_with_a_query_is_a_failure() {
    macro_rules! check {
        ($($server:ident => $action:expr;)*) => {$(
            let $server = TestServer::watch(router()).await;
            let message = failure(tokio::spawn(async move {
                let _ = $action;
            }))
            .await;
            assert_eq!(message, "`/a?x=1` is not a path: give it without a query and a fragment");
        )*};
    }
    check! {
        server => server.hold("/a?x=1");
        server => server.refuse("/a?x=1");
        server => server.cut("/a?x=1");
        server => server.wait_for_received("/a?x=1", 1).await;
    }
}

#[tokio::test]
async fn a_wait_that_takes_too_long_says_what_came() {
    let mut server = TestServer::watch(router()).await;
    server.timeout = Duration::from_millis(50);
    get_path(&server, "/a?b").await;
    let message = failure(tokio::spawn(async move {
        server.wait_for_received("/x", 2).await;
    }))
    .await;
    assert_eq!(
        message,
        "waited for 2 requests to /x\nreceived: [\"GET /a?b\"]\nreports: []"
    );

    let mut server = TestServer::watch(router()).await;
    server.timeout = Duration::from_millis(50);
    let message = failure(tokio::spawn(async move {
        server.wait_for_report().await;
    }))
    .await;
    assert_eq!(
        message,
        "waited for a report of the policy\nreceived: []\nreports: []"
    );
}

/// The URL of a report, taken from a policy header of an answer.
async fn report_path(server: &TestServer) -> String {
    let answer = get_path(server, "/policy").await;
    let at = answer.find("report-uri /.weave").expect("the address");
    answer[at + "report-uri ".len()..]
        .split(['\r', ',', ';', ' '])
        .next()
        .expect("a path")
        .to_owned()
}

#[tokio::test]
async fn each_policy_header_of_an_answer_gets_the_address_of_the_reports() {
    let server = TestServer::watch(router()).await;
    let path = report_path(&server).await;
    let answer = get_path(&server, "/policy").await;
    for line in [
        format!("content-security-policy: default-src 'none'; report-uri {path}"),
        format!("content-security-policy: img-src 'self'; report-uri /theirs {path}"),
        format!("content-security-policy-report-only: script-src 'none'; report-uri {path}"),
    ] {
        assert!(answer.contains(&line), "{line}\n{answer}");
    }
    assert!(!answer.contains("report-to"), "{answer}");
}

#[tokio::test]
async fn a_server_of_start_changes_no_header() {
    let server = TestServer::start(router()).await;
    let to = address(&server.url("/"));
    let mut socket = TcpStream::connect(&to).await.expect("a connection");
    let request = format!("GET /policy HTTP/1.1\r\nHost: {to}\r\nConnection: close\r\n\r\n");
    socket.write_all(request.as_bytes()).await.expect("sent");
    let answer = rest(socket).await;
    assert!(answer.contains("report-to x"), "{answer}");
    assert!(!answer.contains(".weave"), "{answer}");
}

#[tokio::test]
async fn a_report_is_read_and_is_no_received_request() {
    let server = TestServer::watch(router()).await;
    let path = report_path(&server).await;
    let body = json!({ "csp-report": {
        "document-uri": "http://127.0.0.1/policy",
        "effective-directive": "img-src",
        "violated-directive": "default-src",
        "blocked-uri": "http://127.0.0.1/x.png",
        "disposition": "report",
    }});
    let answer = rest(send(&server, &format!("POST {path}"), &body.to_string()).await).await;
    assert!(answer.starts_with("HTTP/1.1 204"), "{answer}");
    server.wait_for_report().await;
    let reports = server.reports();
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].directive, "img-src");
    assert_eq!(reports[0].blocked, "http://127.0.0.1/x.png");
    assert_eq!(reports[0].document, "http://127.0.0.1/policy");
    assert!(reports[0].report_only);
    assert_eq!(reports[0].body, body);
    assert_eq!(server.received().len(), 1, "only the page itself");
}

/// A report that cannot be read must not be lost: a test would see no
/// violation and pass.
#[tokio::test]
async fn a_report_that_cannot_be_read_is_one_too() {
    let server = TestServer::watch(router()).await;
    let path = report_path(&server).await;
    rest(send(&server, &format!("POST {path}"), "no json").await).await;
    // A browser can give only the older name of the directive.
    let old = r#"{"csp-report":{"violated-directive":"style-src 'self'"}}"#;
    rest(send(&server, &format!("POST {path}"), old).await).await;
    let reports = server.reports();
    assert_eq!(reports[0].directive, "");
    assert_eq!(reports[0].body, json!("no json"));
    assert_eq!(reports[1].directive, "style-src");
    assert!(!reports[1].report_only);
}

/// A report goes to the server also when a test refuses its path.
#[tokio::test]
async fn a_rule_is_not_for_the_reports() {
    let server = TestServer::watch(router()).await;
    let path = report_path(&server).await;
    server.refuse(&path);
    rest(send(&server, &format!("POST {path}"), "{}").await).await;
    assert_eq!(server.reports().len(), 1);
}

#[tokio::test]
async fn the_localhost_url_reaches_the_server_on_both_loopback_addresses() {
    let server = TestServer::watch(router()).await;
    let url = server.localhost_url("/a");
    let port = address(&server.url("/"))
        .parse::<SocketAddr>()
        .expect("an address")
        .port();
    assert_eq!(url, format!("http://localhost:{port}/a"));
    let mut hosts = vec!["127.0.0.1"];
    if std::net::TcpListener::bind("[::1]:0").is_ok() {
        hosts.push("[::1]");
    }
    for host in hosts {
        let mut socket = TcpStream::connect(format!("{host}:{port}"))
            .await
            .expect("a connection");
        let request = format!("GET /a HTTP/1.1\r\nHost: localhost:{port}\r\n\r\n");
        socket.write_all(request.as_bytes()).await.expect("sent");
        assert!(rest(socket).await.ends_with("\r\n\r\na"), "{host}");
    }
    assert!(!server.received().is_empty());
}

#[tokio::test]
async fn dropping_the_server_closes_what_is_open() {
    let server = TestServer::watch(router()).await;
    server.hold("/a");
    let held = send(&server, "GET /a", "").await;
    let mut streamed = send(&server, "GET /stream", "").await;
    read_until(&mut streamed, "first").await;
    server.wait_for_received("/a", 1).await;
    drop(server);
    assert_eq!(rest(held).await, "");
    rest(streamed).await;
}

/// An empty answer would let a test pass without a check.
#[tokio::test]
async fn a_server_of_start_has_none_of_this() {
    macro_rules! check {
        ($($method:literal: $server:ident => $action:expr;)*) => {$(
            let $server = TestServer::start(router()).await;
            let message = failure(tokio::spawn(async move {
                let _ = $action;
            }))
            .await;
            assert_eq!(
                message,
                format!("`{}` needs a server from `TestServer::watch`", $method)
            );
        )*};
    }
    check! {
        "localhost_url": server => server.localhost_url("/");
        "received": server => server.received();
        "wait_for_received": server => server.wait_for_received("/", 0).await;
        "hold": server => server.hold("/");
        "refuse": server => server.refuse("/");
        "release": server => server.release();
        "cut": server => server.cut("/");
        "reports": server => server.reports();
        "wait_for_report": server => server.wait_for_report().await;
    }
}
