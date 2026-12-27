//! Each test sends requests to a router with only the cache around it, so an
//! answer that the cache does not take stays plain.

use std::future::Future as _;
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
                    response.extensions_mut().insert(StaticFile {
                        bytes,
                        brotli: None,
                    });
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

fn route_with_brotli(path: &str, body: Bytes, brotli: PathBuf) -> Router {
    Router::new().route(
        path,
        get(move || {
            let (body, brotli) = (body.clone(), brotli.clone());
            async move {
                let mut response = ([(CONTENT_TYPE, "text/css")], body.clone()).into_response();
                response.extensions_mut().insert(StaticFile {
                    bytes: body,
                    brotli: Some(brotli),
                });
                response
            }
        }),
    )
}

fn compress_br(bytes: &[u8], quality: i32) -> Vec<u8> {
    let params = brotli::enc::BrotliEncoderParams {
        quality,
        lgwin: 22,
        ..Default::default()
    };
    let mut out = Vec::new();
    brotli::enc::BrotliCompress(&mut &bytes[..], &mut out, &params).expect("brotli");
    out
}

fn large_compressible() -> Bytes {
    let mut state = 0x9e37_79b9_u32;
    let mut out = Vec::with_capacity(24_000);
    for i in 0..24_000usize {
        if i % 3 == 0 {
            out.push((i % 26) as u8 + b'a');
        } else {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            out.push((state & 0x3f) as u8 + b' ');
        }
    }
    Bytes::from(out)
}

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("weave-compressed-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

#[tokio::test]
async fn a_valid_brotli_file_uses_zero_compressions() {
    let dir = temp_dir("valid");
    let plain = text(1);
    let br11 = compress_br(&plain, 11);
    let path = dir.join("file.br");
    std::fs::write(&path, &br11).expect("write");
    let cache = cache();
    let router = cache.wrap(route_with_brotli("/file", plain.clone(), path));
    for _ in 0..2 {
        let answer = br(&router, "/file").await;
        assert_eq!(answer.status, StatusCode::OK);
        assert_eq!(answer.header(CONTENT_ENCODING), "br");
        assert_eq!(answer.header(CONTENT_LENGTH), br11.len().to_string());
        assert_eq!(answer.body, br11);
        assert_eq!(answer.plain(), plain);
    }
    assert_eq!(cache.encodes(), 0);
    assert_eq!(cache.brotli_reads(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn fifty_first_requests_read_the_brotli_file_once() {
    let dir = temp_dir("fifty");
    let plain = text(1);
    let br11 = compress_br(&plain, 11);
    let path = dir.join("file.br");
    std::fs::write(&path, &br11).expect("write");
    let cache = cache();
    let router = cache.wrap(route_with_brotli("/file", plain, path));
    let asks: Vec<_> = (0..50)
        .map(|_| {
            let router = router.clone();
            tokio::spawn(async move { br(&router, "/file").await })
        })
        .collect();
    for task in asks {
        let answer = task.await.expect("a task");
        assert_eq!(answer.header(CONTENT_ENCODING), "br");
        assert_eq!(answer.body, br11);
    }
    assert_eq!(cache.encodes(), 0);
    assert_eq!(cache.brotli_reads(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn each_bad_brotli_file_compresses_once_with_level_6() {
    let dir = temp_dir("bad");
    let small = text(1);
    let small_valid = compress_br(&small, 11);
    let other_valid = compress_br(&text(2), 11);
    let mut small_extra = small_valid.clone();
    small_extra.push(0);
    let mut same_size = small_valid.clone();
    same_size.resize(small.len(), 0);
    let mut larger = small_valid.clone();
    larger.resize(small.len() + 10, 0);

    let cases: Vec<(&str, Bytes, Option<Vec<u8>>)> = vec![
        ("other", small.clone(), Some(other_valid)),
        (
            "cut",
            small.clone(),
            Some(small_valid[..small_valid.len() - 1].to_vec()),
        ),
        ("extra", small.clone(), Some(small_extra)),
        ("garbage", small.clone(), Some(b"not brotli".to_vec())),
        ("same-size", small.clone(), Some(same_size)),
        ("larger", small.clone(), Some(larger)),
        ("folder", small.clone(), None),
        ("empty", small.clone(), Some(Vec::new())),
    ];
    for (name, plain, bad) in cases {
        let path = dir.join(format!("{name}.br"));
        match bad {
            Some(bytes) => std::fs::write(&path, bytes).expect("write"),
            None => std::fs::create_dir_all(&path).expect("folder"),
        }
        let cache = cache();
        let router = cache.wrap(route_with_brotli("/file", plain.clone(), path));
        let answer = br(&router, "/file").await;
        assert_eq!(answer.status, StatusCode::OK, "{name}");
        assert_eq!(answer.header(CONTENT_ENCODING), "br", "{name}");
        assert_eq!(answer.plain(), plain, "{name}");
        assert_eq!(cache.brotli_reads(), 1, "{name}");
        assert_eq!(cache.encodes(), 1, "{name}");
    }

    let large = large_compressible();
    let large_valid = compress_br(&large, 11);
    assert!(large_valid.len() > 4096, "{}", large_valid.len());
    let mut large_extra = large_valid;
    large_extra.push(0x42);
    assert!(large_extra.len() < large.len());
    let path = dir.join("large-extra.br");
    std::fs::write(&path, &large_extra).expect("write");
    let cache = cache();
    let router = cache.wrap(route_with_brotli("/file", large.clone(), path));
    let answer = br(&router, "/file").await;
    assert_eq!(answer.status, StatusCode::OK);
    assert_eq!(answer.header(CONTENT_ENCODING), "br");
    assert_eq!(answer.plain(), large);
    assert_eq!(cache.brotli_reads(), 1);
    assert_eq!(cache.encodes(), 1);

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn a_brotli_file_that_decompresses_to_more_than_its_plain_file_is_refused() {
    let dir = temp_dir("bomb");
    let shorter = Bytes::from(vec![b'a'; 1024]);
    let longer = Bytes::from(vec![b'a'; 20_000]);
    let compressed_longer = compress_br(&longer, 11);
    assert!(compressed_longer.len() < shorter.len());
    let path = dir.join("bomb.br");
    std::fs::write(&path, &compressed_longer).expect("write");
    let cache = cache();
    let router = cache.wrap(route_with_brotli("/file", shorter.clone(), path));
    let answer = br(&router, "/file").await;
    assert_eq!(answer.status, StatusCode::OK);
    assert_eq!(answer.header(CONTENT_ENCODING), "br");
    assert_eq!(answer.plain(), shorter);
    assert_eq!(cache.brotli_reads(), 1);
    assert_eq!(cache.encodes(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn a_brotli_file_is_ignored_when_the_client_accepts_only_gzip() {
    let dir = temp_dir("gzip");
    let plain = text(1);
    let path = dir.join("file.br");
    std::fs::write(&path, compress_br(&plain, 11)).expect("write");
    let cache = cache();
    let router = cache.wrap(route_with_brotli("/file", plain.clone(), path));
    let answer = ask(router, Method::GET, "/file", Some("gzip")).await;
    assert_eq!(answer.header(CONTENT_ENCODING), "gzip");
    assert_eq!(answer.plain(), plain);
    assert_eq!(cache.brotli_reads(), 0);
    assert_eq!(cache.encodes(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn decompresses_to_refuses_trailing_bytes_at_4096_byte_boundary() {
    // Search for a deterministic input whose level-11 Brotli stream is exactly
    // 4096 bytes, matching the default decoder buffer boundary.
    let mut state = 0x1234_5678_u32;
    let mut base = Vec::with_capacity(20_000);
    for i in 0..20_000usize {
        if i % 4 == 0 {
            base.push((i % 19) as u8 + b'a');
        } else {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            base.push((state & 0x3f) as u8 + b'0');
        }
    }
    let mut lo = 4_000usize;
    let mut hi = base.len();
    while lo < hi {
        let mid = (lo + hi) / 2;
        if compress_br(&base[..mid], 11).len() < 4096 {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    let mut found = None;
    for len in lo.saturating_sub(20)..=(lo + 20).min(base.len()) {
        let plain = &base[..len];
        let compressed = compress_br(plain, 11);
        if compressed.len() == 4096 {
            found = Some((plain.to_vec(), compressed));
            break;
        }
    }
    let (plain, valid) = found.expect("an input compressing to exactly 4096 bytes");
    assert_eq!(valid.len(), 4096);
    assert!(decompresses_to(&valid, &plain).is_ok());
    let mut with_one = valid.clone();
    with_one.push(0);
    assert_eq!(
        decompresses_to(&with_one, &plain),
        Err("it has bytes after its end")
    );
    let mut with_many = valid;
    with_many.extend_from_slice(&[0u8; 4097]);
    assert_eq!(
        decompresses_to(&with_many, &plain),
        Err("it has bytes after its end")
    );
}

fn compress_large_window(bytes: &[u8]) -> Vec<u8> {
    let params = brotli::enc::BrotliEncoderParams {
        quality: 11,
        lgwin: 30,
        large_window: true,
        ..Default::default()
    };
    let mut out = Vec::new();
    brotli::enc::BrotliCompress(&mut &bytes[..], &mut out, &params).expect("brotli");
    out
}

fn short_noise(len: usize) -> Bytes {
    let mut state = 0x2545_f491_u32;
    let bytes: Vec<u8> = (0..len)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state as u8
        })
        .collect();
    Bytes::from(bytes)
}

#[tokio::test]
async fn a_large_window_brotli_file_is_refused() {
    let dir = temp_dir("large-window");
    let plain = text(1);
    let large_win = compress_large_window(&plain);
    assert!(large_win.len() < plain.len());
    let path = dir.join("large-window.br");
    std::fs::write(&path, &large_win).expect("write");
    let cache = cache();
    let router = cache.wrap(route_with_brotli("/file", plain.clone(), path));
    let answer = br(&router, "/file").await;
    assert_eq!(answer.status, StatusCode::OK);
    assert_eq!(answer.header(CONTENT_ENCODING), "br");
    assert_eq!(answer.plain(), plain);
    assert_ne!(answer.body, large_win);
    assert_eq!(cache.brotli_reads(), 1);
    assert_eq!(cache.encodes(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn a_brotli_file_of_only_a_prefix_is_refused() {
    let dir = temp_dir("prefix");
    let plain = text(1);
    let prefix = &plain[..plain.len() / 2];
    let prefix_br = compress_br(prefix, 11);
    assert!(prefix_br.len() < plain.len());
    assert_eq!(
        decompresses_to(&prefix_br, &plain),
        Err("it does not match its file")
    );
    let path = dir.join("prefix.br");
    std::fs::write(&path, &prefix_br).expect("write");
    let cache = cache();
    let router = cache.wrap(route_with_brotli("/file", plain.clone(), path));
    let answer = br(&router, "/file").await;
    assert_eq!(answer.status, StatusCode::OK);
    assert_eq!(answer.header(CONTENT_ENCODING), "br");
    assert_eq!(answer.plain(), plain);
    assert_eq!(cache.brotli_reads(), 1);
    assert_eq!(cache.encodes(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn a_valid_brotli_file_that_is_not_smaller_is_refused() {
    let dir = temp_dir("not-smaller");
    let plain = short_noise(128);
    let valid = compress_br(&plain, 11);
    assert!(
        valid.len() >= plain.len(),
        "{} < {}",
        valid.len(),
        plain.len()
    );
    // Must be a valid stream so only the size checks refuse it.
    assert!(decompresses_to(&valid, &plain).is_ok());
    let path = dir.join("not-smaller.br");
    std::fs::write(&path, &valid).expect("write");
    assert_eq!(
        read_brotli(&path, &plain),
        Err("it is not smaller than its file")
    );
    let cache = cache();
    let router = cache.wrap(route_with_brotli("/file", plain.clone(), path));
    let answer = br(&router, "/file").await;
    assert_eq!(answer.status, StatusCode::OK);
    assert_eq!(answer.header(CONTENT_ENCODING), "br");
    assert_eq!(answer.plain(), plain);
    assert_eq!(cache.brotli_reads(), 1);
    assert_eq!(cache.encodes(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn a_named_pipe_brotli_file_is_refused_without_blocking() {
    let dir = temp_dir("fifo");
    let pipe = dir.join("file.br");
    let status = std::process::Command::new("mkfifo")
        .arg(&pipe)
        .status()
        .expect("mkfifo");
    assert!(status.success());
    let plain = text(1);
    let (tx, rx) = std::sync::mpsc::channel();
    let pipe_for_thread = pipe.clone();
    std::thread::spawn(move || {
        let _ = tx.send(read_brotli(&pipe_for_thread, &plain));
    });
    let result = rx
        .recv_timeout(std::time::Duration::from_secs(2))
        .expect("read_brotli blocked on a named pipe");
    assert_eq!(result, Err("it is not a file"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn read_brotli_returns_each_reason() {
    let dir = temp_dir("reasons");
    let plain = text(1);
    let valid = compress_br(&plain, 11);
    let other = compress_br(&text(2), 11);
    let prefix = compress_br(&plain[..plain.len() / 2], 11);
    let mut longer_plain = plain.to_vec();
    longer_plain.push(b'!');
    let longer = compress_br(&longer_plain, 11);
    let mut extra = valid.clone();
    extra.push(0);
    let invalid = (0u8..=255)
        .map(|b| vec![b, 0xff, 0x00, 0x80, 0x40, 0x20, 0x10, 0x08])
        .find(|bytes| decompresses_to(bytes, &plain) == Err("it is not valid Brotli"))
        .expect("an invalid Brotli byte sequence");
    let large_win = compress_large_window(&plain);
    let noise_plain = short_noise(128);
    let not_smaller = compress_br(&noise_plain, 11);
    assert!(not_smaller.len() >= noise_plain.len());

    let missing = dir.join("missing.br");
    assert_eq!(read_brotli(&missing, &plain), Ok(None));

    let good = dir.join("good.br");
    std::fs::write(&good, &valid).expect("write");
    assert_eq!(read_brotli(&good, &plain), Ok(Some(valid.clone())));

    let folder = dir.join("folder.br");
    std::fs::create_dir_all(&folder).expect("folder");
    assert_eq!(read_brotli(&folder, &plain), Err("it is not a file"));

    let cases = [
        (
            "not-smaller",
            noise_plain.as_ref(),
            not_smaller,
            "it is not smaller than its file",
        ),
        (
            "empty",
            plain.as_ref(),
            Vec::new(),
            "it ends before the end of its stream",
        ),
        (
            "cut",
            plain.as_ref(),
            valid[..valid.len() - 1].to_vec(),
            "it ends before the end of its stream",
        ),
        ("extra", plain.as_ref(), extra, "it has bytes after its end"),
        ("other", plain.as_ref(), other, "it does not match its file"),
        (
            "prefix",
            plain.as_ref(),
            prefix,
            "it does not match its file",
        ),
        (
            "longer",
            plain.as_ref(),
            longer,
            "it is larger than its file",
        ),
        ("invalid", plain.as_ref(), invalid, "it is not valid Brotli"),
        (
            "large-window",
            plain.as_ref(),
            large_win,
            "it is not valid Brotli",
        ),
    ];
    for (name, target, bytes, expected) in cases {
        let path = dir.join(format!("{name}.br"));
        std::fs::write(&path, bytes).expect("write");
        assert_eq!(read_brotli(&path, target), Err(expected), "{name}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
