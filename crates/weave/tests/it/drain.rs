//! The rest of a body that is too large is read to a bound and thrown away
//! before the 413 (ADR 0038, issue 235).

use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::task::{Context, Poll};
use std::time::Duration;

use axum::Router;
use axum::body::{Body, Bytes, HttpBody};
use axum::http::header::CONNECTION;
use axum::http::{Request, StatusCode};
use axum::response::Response;
use axum::routing::post;
use futures_util::{Stream, StreamExt};
use http_body::{Frame, SizeHint};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::Instant;
use tower::ServiceExt;
use weave::{App, PageRequest, PageResult, view};

use crate::__weave_server_fn_custom_add;

/// The limit of most tests.
const LIMIT: usize = 100_000;
/// The most bytes that the server reads of a body after it refused it.
const BOUND: usize = 20 * LIMIT + 64 * 1024;
/// A file of 20 times the limit, as in the issue.
const LARGE: usize = 20 * LIMIT;
const PIECE: usize = 1024;
const FORM: &str = "application/x-www-form-urlencoded";
const MULTIPART: &str = "multipart/form-data; boundary=XyZ";

fn app() -> App {
    let raw = Router::new()
        .route("/api/bytes", post(async |_: Bytes| "read"))
        // The handler gives 413 and never reads the body.
        .route(
            "/api/refuse",
            post(async |_: Body| StatusCode::PAYLOAD_TOO_LARGE),
        );
    App::new()
        .body_limit(LIMIT)
        .route("/", |_: PageRequest| async {
            view! { <p>"a page"</p> }
        })
        .action("/", |_: PageRequest| async {
            PageResult::from(view! { <p>"sent"</p> })
        })
        .server_fn(__weave_server_fn_custom_add())
        .api(raw)
}

/// Each way to get a 413 for the size: the path and the `content-type`.
const PATHS: [(&str, &str); 5] = [
    ("/", FORM),
    ("/", MULTIPART),
    ("/_weave/fn/custom_add", "application/json"),
    ("/api/bytes", "application/octet-stream"),
    ("/api/refuse", "application/octet-stream"),
];

// ---- a body in memory that counts ----

#[derive(Default)]
struct Count {
    /// The bytes that the server took.
    taken: AtomicUsize,
    /// The bytes that are in memory now.
    live: AtomicUsize,
    /// The most bytes in memory while the server read past the limit.
    live_past_limit: AtomicUsize,
}

struct Piece(Vec<u8>, Arc<Count>);

impl AsRef<[u8]> for Piece {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

impl Drop for Piece {
    fn drop(&mut self) {
        self.1.live.fetch_sub(self.0.len(), Ordering::SeqCst);
    }
}

/// Pieces of 1 KiB up to `size` bytes. With `stall`, it then never ends.
struct Pieces {
    size: usize,
    stall: bool,
    count: Arc<Count>,
}

impl Stream for Pieces {
    type Item = Result<Bytes, std::io::Error>;

    fn poll_next(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let count = &self.count;
        let taken = count.taken.load(Ordering::SeqCst);
        if taken >= self.size {
            return if self.stall {
                Poll::Pending
            } else {
                Poll::Ready(None)
            };
        }
        let length = PIECE.min(self.size - taken);
        // Well past the limit, the server has dropped what it kept.
        if taken > LIMIT + 4 * PIECE {
            let live = count.live.load(Ordering::SeqCst);
            count.live_past_limit.fetch_max(live, Ordering::SeqCst);
        }
        count.taken.fetch_add(length, Ordering::SeqCst);
        count.live.fetch_add(length, Ordering::SeqCst);
        let piece = Piece(vec![b'x'; length], Arc::clone(count));
        Poll::Ready(Some(Ok(Bytes::from_owner(piece))))
    }
}

async fn send(
    app: App,
    path: &str,
    kind: &str,
    headers: &[(&str, &str)],
    size: usize,
    stall: bool,
) -> (Response, Arc<Count>) {
    let count = Arc::new(Count::default());
    let body = Body::from_stream(Pieces {
        size,
        stall,
        count: Arc::clone(&count),
    });
    let mut request = Request::post(path).header("content-type", kind);
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let request = request.body(body).expect("a request");
    let answered = app.into_router().oneshot(request);
    let response = tokio::time::timeout(Duration::from_secs(600), answered)
        .await
        .expect("an answer")
        .expect("the router does not fail");
    (response, count)
}

#[tokio::test]
async fn reads_all_of_a_body_within_the_bound_and_keeps_none_of_it() {
    for (path, kind) in PATHS {
        let size = LARGE + 500;
        let (response, count) = send(app(), path, kind, &[], size, false).await;
        assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE, "{path}");
        assert_eq!(count.taken.load(Ordering::SeqCst), size, "{path}: all");
        let live = count.live_past_limit.load(Ordering::SeqCst);
        assert!(live <= 2 * PIECE, "{path}: {live} bytes stay in memory");
        assert!(!response.headers().contains_key(CONNECTION), "{path}");
    }
}

#[tokio::test]
async fn stops_at_the_bound_of_bytes() {
    for (path, kind) in PATHS {
        let (response, count) = send(app(), path, kind, &[], 100 * LIMIT, false).await;
        assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE, "{path}");
        let taken = count.taken.load(Ordering::SeqCst);
        assert!(taken >= BOUND, "{path}: only {taken}");
        // What it read before the refusal, and one piece past each bound.
        assert!(taken <= LIMIT + BOUND + 2 * PIECE, "{path}: {taken}");
        assert_eq!(response.headers()[CONNECTION], "close", "{path}");
    }
}

#[tokio::test(start_paused = true)]
async fn stops_at_the_deadline_and_still_gives_413() {
    let timeout = Duration::from_secs(5);
    for (path, kind) in PATHS {
        let started = Instant::now();
        let app = app().timeout(timeout);
        // Over the limit, and then nothing more.
        let (response, _) = send(app, path, kind, &[], LIMIT + PIECE, true).await;
        assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE, "{path}");
        let waited = started.elapsed();
        assert!(waited >= timeout, "{path}: it did not wait: {waited:?}");
        assert!(waited < 2 * timeout, "{path}: {waited:?}");
        assert_eq!(response.headers()[CONNECTION], "close", "{path}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_request_from_another_site_or_of_another_kind_is_not_drained() {
    let evil = [("origin", "https://evil.example")];
    for (path, kind) in PATHS {
        let (response, count) = send(app(), path, kind, &evil, LARGE, false).await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN, "{path}");
        assert_eq!(count.taken.load(Ordering::SeqCst), 0, "{path}");
    }
    for path in ["/", "/_weave/fn/custom_add"] {
        let (response, count) = send(app(), path, "text/plain", &[], LARGE, false).await;
        assert_eq!(response.status(), StatusCode::UNSUPPORTED_MEDIA_TYPE);
        assert_eq!(count.taken.load(Ordering::SeqCst), 0, "{path}");
    }
}

// ---- a real connection ----

async fn serve(app: App) -> std::net::SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
    let address = listener.local_addr().expect("the address");
    let router = app.into_router();
    tokio::spawn(async move { axum::serve(listener, router).await });
    address
}

fn head(path: &str, kind: &str, length: usize, more: &str) -> String {
    format!(
        "POST {path} HTTP/1.1\r\nhost: localhost\r\ncontent-type: {kind}\r\n\
         content-length: {length}\r\n{more}\r\n"
    )
}

/// The head of one answer, in lower case. The body is read and dropped.
async fn answer(stream: &mut TcpStream) -> std::io::Result<String> {
    let mut data = Vec::new();
    let mut byte = [0; 1];
    while !data.ends_with(b"\r\n\r\n") {
        stream.read_exact(&mut byte).await?;
        data.push(byte[0]);
    }
    let head = String::from_utf8_lossy(&data).to_lowercase();
    let length = head
        .lines()
        .find_map(|line| line.strip_prefix("content-length: "))
        .map_or(0, |value| value.trim().parse().expect("a length"));
    let mut body = vec![0; length];
    stream.read_exact(&mut body).await?;
    Ok(head)
}

async fn in_time<T>(work: impl Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(20), work)
        .await
        .expect("in time")
}

/// As a browser does it: the whole body goes out, then the answer is read.
#[tokio::test]
async fn the_413_arrives_and_the_connection_takes_the_next_request() {
    let address = serve(app()).await;
    for (path, kind) in PATHS {
        in_time(async {
            let mut stream = TcpStream::connect(address).await.expect("a connection");
            let size = LARGE + 500;
            stream
                .write_all(head(path, kind, size, "").as_bytes())
                .await
                .expect("the head");
            stream
                .write_all(&vec![b'x'; size])
                .await
                .unwrap_or_else(|error| panic!("{path}: the body did not go out: {error}"));
            let first = answer(&mut stream)
                .await
                .unwrap_or_else(|error| panic!("{path}: no answer: {error}"));
            assert!(first.starts_with("http/1.1 413"), "{path}: {first}");
            stream
                .write_all(b"GET / HTTP/1.1\r\nhost: localhost\r\n\r\n")
                .await
                .expect("the next request");
            let next = answer(&mut stream).await.expect("the next answer");
            assert!(next.starts_with("http/1.1 200"), "{path}: {next}");
        })
        .await;
    }
}

#[tokio::test]
async fn a_body_far_over_the_bound_does_not_keep_the_server_reading() {
    let address = serve(app()).await;
    for (path, kind) in PATHS {
        in_time(async {
            let mut stream = TcpStream::connect(address).await.expect("a connection");
            let size = 1000 * LARGE;
            stream
                .write_all(head(path, kind, size, "").as_bytes())
                .await
                .expect("the head");
            let piece = vec![b'x'; 64 * 1024];
            let mut sent = 0;
            while sent < size && stream.write_all(&piece).await.is_ok() {
                sent += piece.len();
            }
            // The bound, and what the buffers of the two sockets hold.
            assert!(sent < BOUND + 32 * 1024 * 1024, "{path}: {sent} went out");
        })
        .await;
    }
}

/// Without a declared length, only the reading itself can find the bound.
#[tokio::test]
async fn a_chunked_body_far_over_the_bound_does_not_keep_the_server_reading() {
    let address = serve(app()).await;
    for (path, kind) in PATHS {
        in_time(async {
            let mut stream = TcpStream::connect(address).await.expect("a connection");
            let head = format!(
                "POST {path} HTTP/1.1\r\nhost: localhost\r\ncontent-type: {kind}\r\n\
                 transfer-encoding: chunked\r\n\r\n"
            );
            stream.write_all(head.as_bytes()).await.expect("the head");
            let chunk = chunk();
            let size = 1000 * LARGE;
            let mut sent = 0;
            while sent < size && stream.write_all(&chunk).await.is_ok() {
                sent += chunk.len();
            }
            // The bound, and what the buffers of the two sockets hold.
            assert!(sent < BOUND + 32 * 1024 * 1024, "{path}: {sent} went out");
        })
        .await;
    }
}

/// One chunk of 64 KiB.
fn chunk() -> Vec<u8> {
    let mut chunk = format!("{:x}\r\n", 64 * 1024).into_bytes();
    chunk.extend_from_slice(&[b'x'; 64 * 1024]);
    chunk.extend_from_slice(b"\r\n");
    chunk
}

#[tokio::test]
async fn a_client_that_asks_first_is_not_told_to_send() {
    let address = serve(app()).await;
    // These know from the declared length, or never read.
    for (path, kind) in PATHS {
        if path == "/api/bytes" {
            continue;
        }
        in_time(async {
            let mut stream = TcpStream::connect(address).await.expect("a connection");
            let head = head(path, kind, LARGE, "expect: 100-continue\r\n");
            stream.write_all(head.as_bytes()).await.expect("the head");
            let first = answer(&mut stream).await.expect("an answer");
            assert!(first.starts_with("http/1.1 413"), "{path}: {first}");
        })
        .await;
    }
}

/// The extractor of axum reads before it knows that the body is too large. The
/// client then sends, and gets its 413.
#[tokio::test]
async fn an_extractor_tells_a_client_to_send_and_then_gives_413() {
    let address = serve(app()).await;
    in_time(async {
        let mut stream = TcpStream::connect(address).await.expect("a connection");
        let head = head(
            "/api/bytes",
            "application/octet-stream",
            LARGE,
            "expect: 100-continue\r\n",
        );
        stream.write_all(head.as_bytes()).await.expect("the head");
        let first = answer(&mut stream).await.expect("an answer");
        assert!(first.starts_with("http/1.1 100"), "{first}");
        stream
            .write_all(&vec![b'x'; LARGE])
            .await
            .expect("the body");
        let last = answer(&mut stream).await.expect("an answer");
        assert!(last.starts_with("http/1.1 413"), "{last}");
    })
    .await;
}

/// A body with a declared length, as a browser sends it. Like the body of
/// hyper, it then says how much of it is left.
struct Declared(Body, u64);

impl HttpBody for Declared {
    type Data = Bytes;
    type Error = axum::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, axum::Error>>> {
        let frame = Pin::new(&mut self.0).poll_frame(context);
        if let Poll::Ready(Some(Ok(frame))) = &frame {
            let length = frame.data_ref().map_or(0, Bytes::len);
            self.1 = self.1.saturating_sub(length as u64);
        }
        frame
    }

    fn size_hint(&self) -> SizeHint {
        SizeHint::with_exact(self.1)
    }
}

async fn send_declared(app: App, path: &str, kind: &str, size: usize) -> (Response, Arc<Count>) {
    let count = Arc::new(Count::default());
    let pieces = Pieces {
        size,
        stall: false,
        count: Arc::clone(&count),
    };
    let body = Body::new(Declared(Body::from_stream(pieces), size as u64));
    let request = Request::post(path)
        .header("content-type", kind)
        .body(body)
        .expect("a request");
    let response = app.into_router().oneshot(request).await.unwrap();
    (response, count)
}

/// One path of each kind of route. None of them reads a body of this size
/// before the refusal.
const KINDS: [(&str, &str); 3] = [
    ("/", FORM),
    ("/_weave/fn/custom_add", "application/json"),
    ("/api/refuse", "application/octet-stream"),
];

#[tokio::test]
async fn a_declared_length_of_the_bound_is_read_to_its_end() {
    for (path, kind) in KINDS {
        let (response, count) = send_declared(app(), path, kind, BOUND).await;
        assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE, "{path}");
        assert!(!response.headers().contains_key(CONNECTION), "{path}");
        assert_eq!(count.taken.load(Ordering::SeqCst), BOUND, "{path}");
    }
}

#[tokio::test]
async fn a_declared_length_over_the_bound_is_not_read() {
    for (path, kind) in KINDS {
        let (response, count) = send_declared(app(), path, kind, BOUND + 1).await;
        assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE, "{path}");
        assert_eq!(response.headers()[CONNECTION], "close", "{path}");
        assert_eq!(count.taken.load(Ordering::SeqCst), 0, "{path}");
    }
}

/// The handler reads one piece first. What is left of the length decides.
#[tokio::test]
async fn after_a_part_is_read_the_rest_of_the_length_decides() {
    let app = || {
        let part = Router::new().route(
            "/api/part",
            post(async |body: Body| {
                let mut pieces = body.into_data_stream();
                pieces.next().await;
                StatusCode::PAYLOAD_TOO_LARGE
            }),
        );
        app().api(part)
    };
    for (size, read, close) in [
        (PIECE + BOUND, PIECE + BOUND, false),
        (PIECE + BOUND + 1, PIECE, true),
    ] {
        let (response, count) = send_declared(app(), "/api/part", FORM, size).await;
        assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
        assert_eq!(response.headers().contains_key(CONNECTION), close, "{size}");
        assert_eq!(count.taken.load(Ordering::SeqCst), read, "{size}");
    }
}

/// An extractor of axum reads to the limit first.
#[tokio::test]
async fn an_extractor_reads_to_its_limit_and_no_more_of_a_body_over_the_bound() {
    let size = LIMIT + BOUND + 2 * PIECE;
    let kind = "application/octet-stream";
    let (response, count) = send_declared(app(), "/api/bytes", kind, size).await;
    assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(response.headers()[CONNECTION], "close");
    let taken = count.taken.load(Ordering::SeqCst);
    assert!(taken <= LIMIT + PIECE, "{taken}");
}

/// Only the head goes out. The answer does not wait for the body.
#[tokio::test]
async fn a_declared_length_over_the_bound_is_answered_at_once() {
    let address = serve(app()).await;
    for (path, kind) in PATHS {
        in_time(async {
            let mut stream = TcpStream::connect(address).await.expect("a connection");
            if path == "/api/bytes" {
                // The extractor waits for the body up to its limit.
                return continue_with_extractor(&mut stream, path, kind).await;
            }
            stream
                .write_all(head(path, kind, BOUND + 1, "").as_bytes())
                .await
                .expect("the head");
            let first = answer(&mut stream).await.expect("an answer");
            assert!(first.starts_with("http/1.1 413"), "{path}: {first}");
            assert!(first.contains("connection: close"), "{path}: {first}");
        })
        .await;
    }
}

/// Sends the head and the bytes up to the limit of the extractor, and no more.
async fn continue_with_extractor(stream: &mut TcpStream, path: &str, kind: &str) {
    let head = head(path, kind, LIMIT + BOUND + 1024 * 1024, "");
    stream.write_all(head.as_bytes()).await.expect("the head");
    stream
        .write_all(&vec![b'x'; LIMIT + 1])
        .await
        .expect("the start of the body");
    let first = answer(stream).await.expect("an answer");
    assert!(first.starts_with("http/1.1 413"), "{path}: {first}");
    assert!(first.contains("connection: close"), "{path}: {first}");
}

/// hyper sends `100 Continue` only for HTTP/1.1, and takes the last `expect`.
#[tokio::test]
async fn an_expect_that_hyper_ignores_does_not_stop_the_reading() {
    let cases: [(axum::http::Version, &[&str]); 2] = [
        (axum::http::Version::HTTP_10, &["100-continue"]),
        (axum::http::Version::HTTP_11, &["100-continue", "other"]),
    ];
    for (version, values) in cases {
        for path in ["/", "/api/refuse"] {
            let count = Arc::new(Count::default());
            let pieces = Pieces {
                size: LARGE,
                stall: false,
                count: Arc::clone(&count),
            };
            let mut request = Request::post(path)
                .version(version)
                .header("content-type", FORM);
            for value in values {
                request = request.header("expect", *value);
            }
            let request = request.body(Body::from_stream(pieces)).expect("a request");
            let response = app().into_router().oneshot(request).await.unwrap();
            assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
            let taken = count.taken.load(Ordering::SeqCst);
            assert_eq!(taken, LARGE, "{path} {version:?}");
        }
    }
}

#[tokio::test]
async fn a_handler_that_keeps_the_body_gives_close() {
    let kept = Router::new().route(
        "/api/keep",
        post(async |body: Body| {
            tokio::spawn(async move {
                let _body = body;
                std::future::pending::<()>().await;
            });
            StatusCode::PAYLOAD_TOO_LARGE
        }),
    );
    let app = app().api(kept);
    let (response, count) = send(app, "/api/keep", FORM, &[], LARGE, false).await;
    assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(response.headers()[CONNECTION], "close");
    assert_eq!(count.taken.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn a_handler_that_read_a_part_gets_the_rest_read() {
    let part = Router::new().route(
        "/api/part",
        post(async |body: Body| {
            let mut pieces = body.into_data_stream();
            pieces.next().await;
            StatusCode::PAYLOAD_TOO_LARGE
        }),
    );
    let (response, count) = send(app().api(part), "/api/part", FORM, &[], LARGE, false).await;
    assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
    assert!(!response.headers().contains_key(CONNECTION));
    assert_eq!(count.taken.load(Ordering::SeqCst), LARGE);
}

#[tokio::test]
async fn a_chunked_body_gets_its_413_and_keeps_the_connection() {
    let address = serve(app()).await;
    for (path, kind) in PATHS {
        in_time(async {
            let mut stream = TcpStream::connect(address).await.expect("a connection");
            let head = format!(
                "POST {path} HTTP/1.1\r\nhost: localhost\r\ncontent-type: {kind}\r\n\
                 transfer-encoding: chunked\r\n\r\n"
            );
            stream.write_all(head.as_bytes()).await.expect("the head");
            let chunk = chunk();
            for _ in 0..30 {
                stream.write_all(&chunk).await.expect("a chunk");
            }
            stream.write_all(b"0\r\n\r\n").await.expect("the end");
            let first = answer(&mut stream).await.expect("an answer");
            assert!(first.starts_with("http/1.1 413"), "{path}: {first}");
            stream
                .write_all(b"GET / HTTP/1.1\r\nhost: localhost\r\n\r\n")
                .await
                .expect("the next request");
            let next = answer(&mut stream).await.expect("the next answer");
            assert!(next.starts_with("http/1.1 200"), "{path}: {next}");
        })
        .await;
    }
}
