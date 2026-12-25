//! Each test sends requests to a router with only the cache around it, so an
//! answer that the cache does not take stays plain.

use std::future::Future as _;
use std::io::Read as _;
use std::task::Poll;

use axum::body::Body;
use axum::http::header::{ACCEPT_ENCODING, CONTENT_ENCODING, CONTENT_LENGTH, CONTENT_TYPE, VARY};
use axum::http::{HeaderMap, Method, Request, StatusCode};
use axum::routing::get;
use http_body_util::BodyExt as _;

use super::*;

const IMMUTABLE: &str = "public, max-age=31536000, immutable";

/// Text that compresses, and that is different for each `seed`.
fn text(seed: u32) -> Bytes {
    let lines: String = (0..200)
        .map(|line| {
            format!(
                ".c{seed}-{line} {{ margin: {}px; color: #333 }}\n",
                line % 7
            )
        })
        .collect();
    Bytes::from(lines)
}

/// A route that answers `path` with `body`. With `marked`, the answer says
/// that Weave read these bytes from a static file.
fn route(
    path: &str,
    body: Bytes,
    headers: &'static [(&'static str, &'static str)],
    marked: Option<Bytes>,
) -> Router {
    Router::new().route(
        path,
        get(move || {
            let (body, marked) = (body.clone(), marked.clone());
            async move {
                let mut response = ([(CONTENT_TYPE, "text/css")], body).into_response();
                for (name, value) in headers {
                    response
                        .headers_mut()
                        .append(*name, axum::http::HeaderValue::from_static(value));
                }
                if let Some(bytes) = marked {
                    response.extensions_mut().insert(StaticFile(bytes));
                }
                response
            }
        }),
    )
}

/// A static file at `/file`.
fn file(body: Bytes) -> Router {
    route("/file", body.clone(), &[], Some(body))
}

fn cache() -> Arc<Cache> {
    Cache::new(String::new(), Limits::default())
}

struct Answer {
    status: StatusCode,
    headers: HeaderMap,
    body: Vec<u8>,
}

impl Answer {
    fn header(&self, name: axum::http::HeaderName) -> &str {
        self.headers
            .get(name)
            .map_or("", |value| value.to_str().expect("text"))
    }

    fn plain(&self) -> Vec<u8> {
        let mut plain = Vec::new();
        match self.header(CONTENT_ENCODING) {
            "br" => {
                brotli::Decompressor::new(&self.body[..], 4096)
                    .read_to_end(&mut plain)
                    .expect("brotli");
            }
            "gzip" => {
                flate2::read::GzDecoder::new(&self.body[..])
                    .read_to_end(&mut plain)
                    .expect("gzip");
            }
            _ => plain.clone_from(&self.body),
        }
        plain
    }
}

async fn ask(router: Router, method: Method, path: &str, accept: Option<&str>) -> Answer {
    let mut request = Request::builder().method(method).uri(path);
    if let Some(accept) = accept {
        request = request.header(ACCEPT_ENCODING, accept);
    }
    let request = request.body(Body::empty()).expect("a request");
    let response = router.oneshot(request).await.expect("an answer");
    let status = response.status();
    let headers = response.headers().clone();
    let body = response.into_body().collect().await.expect("a body");
    Answer {
        status,
        headers,
        body: body.to_bytes().to_vec(),
    }
}

async fn br(router: &Router, path: &str) -> Answer {
    ask(router.clone(), Method::GET, path, Some("br")).await
}

#[tokio::test]
async fn a_second_request_does_not_compress_again() {
    let cache = cache();
    let router = cache.wrap(file(text(1)));
    let first = br(&router, "/file").await;
    let second = br(&router, "/file").await;
    for answer in [&first, &second] {
        assert_eq!(answer.status, StatusCode::OK);
        assert_eq!(answer.header(CONTENT_ENCODING), "br");
        assert_eq!(answer.header(VARY), "accept-encoding");
        assert_eq!(answer.header(CONTENT_LENGTH), answer.body.len().to_string());
        assert_eq!(answer.plain(), text(1));
    }
    assert_eq!(first.body, second.body);
    assert_eq!(cache.encodes(), 1);
}

#[tokio::test]
async fn each_encoding_is_compressed_once() {
    let cache = cache();
    let router = cache.wrap(file(text(1)));
    for encoding in ["br", "gzip", "br", "gzip"] {
        let answer = ask(router.clone(), Method::GET, "/file", Some(encoding)).await;
        assert_eq!(answer.header(CONTENT_ENCODING), encoding);
        assert_eq!(answer.plain(), text(1));
    }
    assert_eq!(cache.encodes(), 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn fifty_first_requests_compress_once() {
    let cache = cache();
    let router = cache.wrap(file(text(1)));
    let asks: Vec<_> = (0..50)
        .map(|_| {
            let router = router.clone();
            tokio::spawn(async move { br(&router, "/file").await })
        })
        .collect();
    for ask in asks {
        let answer = ask.await.expect("a task");
        assert_eq!(answer.header(CONTENT_ENCODING), "br");
        assert_eq!(answer.plain(), text(1));
    }
    assert_eq!(cache.encodes(), 1);
}

#[tokio::test]
async fn a_client_that_goes_away_does_not_stop_the_work() {
    let cache = cache();
    let router = cache.wrap(file(text(1)));
    // No file can be compressed while the test holds the permits.
    let permits = Arc::clone(&cache.permits)
        .acquire_many_owned(2)
        .await
        .expect("the permits");
    let mut first = Box::pin(br(&router, "/file"));
    for _ in 0..8 {
        let done =
            std::future::poll_fn(|context| Poll::Ready(first.as_mut().poll(context).is_ready()))
                .await;
        assert!(!done, "the answer waits for the compressed bytes");
        tokio::task::yield_now().await;
    }
    drop(first);
    drop(permits);
    // The work ends without another request.
    let kept = async {
        while cache.kept().0 == 0 {
            tokio::task::yield_now().await;
        }
    };
    tokio::time::timeout(std::time::Duration::from_secs(60), kept)
        .await
        .expect("the file is kept");
    assert_eq!(br(&router, "/file").await.header(CONTENT_ENCODING), "br");
    assert_eq!(cache.encodes(), 1);
}

#[tokio::test]
async fn work_that_fails_leaves_the_file_plain_and_nothing_kept() {
    let cache = cache();
    let router = cache.wrap(file(text(1)));
    cache.permits.close();
    for _ in 0..2 {
        let answer = br(&router, "/file").await;
        assert_eq!(answer.status, StatusCode::OK);
        // The layer around the cache compresses it.
        assert_eq!(answer.header(CONTENT_ENCODING), "");
        assert_eq!(answer.body, text(1));
    }
    let slots = cache.slots();
    assert!(slots.map.is_empty());
    assert_eq!(slots.waiting, 0);
}

#[tokio::test]
async fn files_that_wait_for_their_turn_have_a_memory_limit() {
    let limits = Limits {
        waiting: text(1).len() * 3 / 2,
        ..Limits::default()
    };
    let cache = Cache::new(String::new(), limits);
    let first = cache.wrap(file(text(1)));
    let second = cache.wrap(file(text(2)));
    let permits = Arc::clone(&cache.permits)
        .acquire_many_owned(2)
        .await
        .expect("the permits");
    let mut waits = Box::pin(br(&first, "/file"));
    let done =
        std::future::poll_fn(|context| Poll::Ready(waits.as_mut().poll(context).is_ready())).await;
    assert!(!done);
    // There is no room for a second file: it does not wait.
    let answer = tokio::time::timeout(std::time::Duration::from_secs(60), br(&second, "/file"))
        .await
        .expect("an answer at once");
    assert_eq!(answer.header(CONTENT_ENCODING), "");
    assert_eq!(answer.body, text(2));
    drop(permits);
    assert_eq!(waits.await.header(CONTENT_ENCODING), "br");
    // The first file gave its room back.
    assert_eq!(br(&second, "/file").await.header(CONTENT_ENCODING), "br");
    assert_eq!(cache.kept().0, 2);
}

#[tokio::test]
async fn another_content_at_the_same_path_is_compressed_again() {
    let cache = cache();
    for seed in [1, 2] {
        let router = cache.wrap(file(text(seed)));
        assert_eq!(br(&router, "/file").await.plain(), text(seed));
    }
    assert_eq!(cache.encodes(), 2);
}

#[tokio::test]
async fn the_memory_has_a_limit() {
    let one = {
        let cache = cache();
        br(&cache.wrap(file(text(1))), "/file").await.body.len()
    };
    let limits = [
        Limits {
            entries: 2,
            ..Limits::default()
        },
        Limits {
            bytes: one * 5 / 2,
            ..Limits::default()
        },
    ];
    for limits in limits {
        let cache = Cache::new(String::new(), limits);
        let routers: Vec<_> = (1..=3).map(|seed| cache.wrap(file(text(seed)))).collect();
        for router in &routers[..2] {
            br(router, "/file").await;
        }
        // The first file was used after the second, so the second one goes.
        br(&routers[0], "/file").await;
        br(&routers[2], "/file").await;
        let (count, bytes) = cache.kept();
        assert_eq!(count, 2);
        assert!(bytes <= limits.bytes);
        assert_eq!(cache.encodes(), 3);
        br(&routers[0], "/file").await;
        assert_eq!(cache.encodes(), 3);
        br(&routers[1], "/file").await;
        assert_eq!(cache.encodes(), 4);
    }
}

#[tokio::test]
async fn a_compressed_file_over_the_byte_limit_is_sent_and_not_kept() {
    let limits = Limits {
        bytes: 1,
        ..Limits::default()
    };
    let cache = Cache::new(String::new(), limits);
    let router = cache.wrap(file(text(1)));
    let answer = br(&router, "/file").await;
    assert_eq!(answer.header(CONTENT_ENCODING), "br");
    assert_eq!(answer.plain(), text(1));
    let slots = cache.slots();
    assert!(slots.map.is_empty());
    assert_eq!(slots.waiting, 0);
}

/// Asks two times and expects that the cache leaves the answer as it is.
async fn passes(router: Router, path: &str, method: Method, accept: Option<&str>) {
    let cache = cache();
    let router = cache.wrap(router);
    for _ in 0..2 {
        let answer = ask(router.clone(), method.clone(), path, accept).await;
        assert_eq!(answer.header(CONTENT_ENCODING), "", "{method} {path}");
    }
    assert_eq!(
        (cache.encodes(), cache.kept()),
        (0, (0, 0)),
        "{method} {path}"
    );
}

#[tokio::test]
async fn answers_that_are_not_public_static_files_pass() {
    let private: [&[(&str, &str)]; 6] = [
        &[("set-cookie", "a=b")],
        &[("cache-control", "private, max-age=60")],
        &[("cache-control", "No-Store")],
        &[("vary", "Cookie")],
        &[("vary", "accept-encoding, *")],
        &[("content-range", "bytes 0-1/2")],
    ];
    for headers in private {
        let router = route("/file", text(1), headers, Some(text(1)));
        passes(router, "/file", Method::GET, Some("br")).await;
    }
    // A page: Weave did not read it from a file.
    passes(route("/", text(1), &[], None), "/", Method::GET, Some("br")).await;
    // A middleware wrote other bytes.
    let rewritten = route("/file", text(2), &[], Some(text(1)));
    passes(rewritten, "/file", Method::GET, Some("br")).await;
    // A route of the app that says immutable.
    let immutable: &[(&str, &str)] = &[("cache-control", IMMUTABLE)];
    passes(
        route("/api", text(1), immutable, None),
        "/api",
        Method::GET,
        Some("br"),
    )
    .await;
    // A route below `/_surface/` that does not say it.
    let surface = route("/_surface/a.css", text(1), &[], None);
    passes(surface, "/_surface/a.css", Method::GET, Some("br")).await;
    passes(file(text(1)), "/file", Method::HEAD, Some("br")).await;
    passes(file(text(1)), "/file", Method::GET, None).await;
    passes(file(text(1)), "/file", Method::GET, Some("identity")).await;
    passes(
        file(Bytes::from_static(b"a{}")),
        "/file",
        Method::GET,
        Some("br"),
    )
    .await;
}

#[tokio::test]
async fn a_file_over_the_size_limit_passes() {
    let limits = Limits {
        file: 100,
        ..Limits::default()
    };
    let cache = Cache::new(String::new(), limits);
    let router = cache.wrap(file(text(1)));
    assert_eq!(br(&router, "/file").await.header(CONTENT_ENCODING), "");
    assert_eq!(cache.encodes(), 0);
}

#[tokio::test]
async fn an_immutable_answer_below_surface_is_kept_also_when_nested() {
    let immutable: &[(&str, &str)] = &[("cache-control", IMMUTABLE)];
    for nest in ["", "/app"] {
        let path = format!("{nest}/_surface/a.css");
        let cache = Cache::new(nest.to_owned(), Limits::default());
        let router = cache.wrap(route(&path, text(1), immutable, None));
        for _ in 0..2 {
            assert_eq!(br(&router, &path).await.plain(), text(1));
        }
        assert_eq!(cache.encodes(), 1, "{path}");
    }
}

#[tokio::test]
async fn accept_encoding_is_read_as_before() {
    let cache = cache();
    let router = cache.wrap(file(text(1)));
    for (accept, encoding) in [
        ("br;q=0, gzip", "gzip"),
        ("gzip;q=1.0, br;q=0.1", "gzip"),
        ("*", "br"),
        ("br;q=0, *", "gzip"),
        ("x-gzip", "gzip"),
        ("deflate", ""),
    ] {
        let answer = ask(router.clone(), Method::GET, "/file", Some(accept)).await;
        assert_eq!(answer.header(CONTENT_ENCODING), encoding, "{accept}");
        assert_eq!(answer.plain(), text(1), "{accept}");
    }
    for accept in ["identity;q=0", "*;q=0"] {
        let answer = ask(router.clone(), Method::GET, "/file", Some(accept)).await;
        assert_eq!(answer.status, StatusCode::NOT_ACCEPTABLE, "{accept}");
    }
}
