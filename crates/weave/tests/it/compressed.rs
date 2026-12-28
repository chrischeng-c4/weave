//! A static file is compressed one time (ADR 0036). The tests of the cache
//! itself are beside it; these send requests to whole apps.

use std::fs::{self, File};
use std::io::Read as _;
use std::time::SystemTime;

use axum::body::Body;
use axum::http::{HeaderMap, Method, Request, StatusCode};
use http_body_util::BodyExt;
use tower::ServiceExt;
use weave::App;

use super::static_export::Temp;

/// Text that compresses.
fn text(letter: char) -> String {
    (0..400)
        .map(|line| format!(".{letter}{line} {{ margin: {}px }}\n", line % 9))
        .collect()
}

fn folder(name: &str) -> Temp {
    let temp = Temp::new(&format!("compressed-{name}"));
    temp.write("public/style.css", &text('a'));
    temp.write("pkg/app.js", &text('p'));
    temp
}

fn app(temp: &Temp) -> App {
    App::new()
        .public_dir(temp.join("public"))
        .package("app")
        .package_dir(temp.join("pkg"))
        .merge(weave_surface::assets_router())
}

struct Answer {
    status: StatusCode,
    headers: HeaderMap,
    body: Vec<u8>,
}

impl Answer {
    fn header(&self, name: &str) -> &str {
        self.headers
            .get(name)
            .map_or("", |value| value.to_str().expect("text"))
    }

    fn plain(&self) -> Vec<u8> {
        let mut plain = Vec::new();
        match self.header("content-encoding") {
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

async fn ask(router: axum::Router, method: Method, path: &str, headers: &[(&str, &str)]) -> Answer {
    let mut request = Request::builder().method(method).uri(path);
    for (name, value) in headers {
        request = request.header(*name, *value);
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

/// The paths of the static files, without a base path.
fn paths() -> [String; 4] {
    let hashed = {
        use sha2::{Digest as _, Sha256};
        let hash: String = Sha256::digest(text('a'))[..8]
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        format!("/style.{hash}.css")
    };
    [
        "/style.css".to_owned(),
        hashed,
        "/_weave/app.js".to_owned(),
        weave_surface::css_href(""),
    ]
}

/// A compressed static file has a length, the bytes of the plain file and the
/// headers of the plain answer.
async fn check(router: &axum::Router, path: &str) {
    let plain = ask(router.clone(), Method::GET, path, &[]).await;
    assert_eq!(plain.status, StatusCode::OK, "{path}");
    assert_eq!(plain.header("content-encoding"), "", "{path}");
    for encoding in ["br", "gzip"] {
        let accept = [("accept-encoding", encoding)];
        for _ in 0..2 {
            let answer = ask(router.clone(), Method::GET, path, &accept).await;
            assert_eq!(answer.header("content-encoding"), encoding, "{path}");
            assert_eq!(
                answer.header("content-length"),
                answer.body.len().to_string(),
                "{path}"
            );
            assert_eq!(answer.plain(), plain.body, "{path}");
            assert_eq!(answer.headers.get_all("vary").iter().count(), 1, "{path}");
            assert_eq!(answer.header("vary"), "accept-encoding", "{path}");
            assert_eq!(answer.header("accept-ranges"), "", "{path}");
            for name in ["etag", "cache-control", "content-type"] {
                assert_eq!(answer.header(name), plain.header(name), "{path} {name}");
            }
        }
    }
}

#[tokio::test]
async fn each_static_file_is_sent_with_its_length() {
    let temp = folder("files");
    let router = app(&temp).into_router();
    for path in paths() {
        check(&router, &path).await;
    }
    let nested = app(&temp).base_path_nested("/base").into_router();
    for path in paths() {
        check(&nested, &format!("/base{path}")).await;
    }
}

#[tokio::test]
async fn the_surface_stylesheet_has_a_high_level() {
    let router = app(&folder("level")).into_router();
    let path = weave_surface::css_href("");
    let answer = ask(router, Method::GET, &path, &[("accept-encoding", "br")]).await;
    // 224 KB are 29 KB with level 4 and 23 KB with level 9.
    assert!(answer.body.len() < 26_000, "{}", answer.body.len());
}

#[tokio::test]
async fn head_304_and_range_are_as_before() {
    let temp = folder("conditions");
    let br = ("accept-encoding", "br");
    for (router, base) in [
        (app(&temp).into_router(), ""),
        (app(&temp).base_path_nested("/base").into_router(), "/base"),
    ] {
        let path = format!("{base}/style.css");
        let got = ask(router.clone(), Method::GET, &path, &[br]).await;
        let head = ask(router.clone(), Method::HEAD, &path, &[br]).await;
        assert_eq!(head.status, StatusCode::OK);
        assert!(head.body.is_empty());
        assert_eq!(head.header("etag"), got.header("etag"));
        if base.is_empty() {
            assert_eq!(head.header("content-encoding"), "br");
            assert_eq!(head.header("content-length"), "");
        } else {
            // The nested router gives the layers no body.
            assert_eq!(head.header("content-encoding"), "");
            assert_eq!(head.header("content-length"), text('a').len().to_string());
        }
        let tag = ("if-none-match", got.header("etag"));
        let same = ask(router.clone(), Method::GET, &path, &[br, tag]).await;
        assert_eq!(same.status, StatusCode::NOT_MODIFIED);
        assert!(same.body.is_empty());
        assert_eq!(same.header("content-encoding"), "");
        assert_eq!(same.header("etag"), got.header("etag"));
        let range = ("range", "bytes=0-9");
        let part = ask(router, Method::GET, &path, &[br, range]).await;
        assert_eq!(part.status, StatusCode::OK);
        assert_eq!(part.plain(), text('a').into_bytes());
    }
}

/// Writes `content` and puts the time of before back.
fn rewrite(temp: &Temp, file: &str, content: &str) {
    let path = temp.join(file);
    let time: SystemTime = fs::metadata(&path)
        .and_then(|metadata| metadata.modified())
        .expect("a time");
    fs::write(&path, content).expect("the file");
    File::options()
        .write(true)
        .open(&path)
        .and_then(|file| file.set_modified(time))
        .expect("the time");
}

#[tokio::test]
async fn a_changed_file_is_never_an_old_copy() {
    let temp = folder("changed");
    let router = app(&temp).into_router();
    let br = [("accept-encoding", "br")];
    for (file, path) in [
        ("public/style.css", "/style.css"),
        ("pkg/app.js", "/_weave/app.js"),
    ] {
        ask(router.clone(), Method::GET, path, &br).await;
        // The same size and the same time, so the same `etag`.
        let other = fs::read_to_string(temp.join(file))
            .expect("the file")
            .replace("margin", "border");
        rewrite(&temp, file, &other);
        let answer = ask(router.clone(), Method::GET, path, &br).await;
        assert_eq!(answer.plain(), other.into_bytes(), "{path}");
    }
}

#[tokio::test]
async fn the_development_mode_keeps_nothing() {
    let temp = folder("dev");
    let router = app(&temp).dev("1").into_router();
    let br = [("accept-encoding", "br")];
    let answer = ask(router, Method::GET, "/style.css", &br).await;
    assert_eq!(answer.header("content-encoding"), "br");
    assert_eq!(answer.header("content-length"), "");
    assert_eq!(answer.plain(), text('a').into_bytes());
}

#[tokio::test]
async fn without_compression_a_file_stays_plain() {
    let temp = folder("off");
    let router = app(&temp).compression(false).into_router();
    for path in paths() {
        for _ in 0..2 {
            let answer = ask(
                router.clone(),
                Method::GET,
                &path,
                &[("accept-encoding", "br")],
            )
            .await;
            assert_eq!(answer.header("content-encoding"), "", "{path}");
            assert_eq!(answer.header("vary"), "", "{path}");
        }
    }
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

/// Bytes that compress to more than 4096 bytes with Brotli level 11, yet stay
/// smaller than the plain input.
fn large_compressible() -> Vec<u8> {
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
    out
}

fn write_bytes(temp: &Temp, path: &str, bytes: &[u8]) {
    let path = temp.join(path);
    fs::create_dir_all(path.parent().expect("a parent")).expect("the folder");
    fs::write(path, bytes).expect("the file");
}

async fn reference_br(plain: &[u8], file_name: &str) -> Vec<u8> {
    let temp = Temp::new(&format!("compressed-ref-{file_name}"));
    write_bytes(&temp, &format!("pkg/{file_name}"), plain);
    let router = app(&temp).into_router();
    ask(
        router,
        Method::GET,
        &format!("/_weave/{file_name}"),
        &[("accept-encoding", "br")],
    )
    .await
    .body
}

#[tokio::test]
async fn a_package_file_serves_its_brotli_file_at_the_first_request() {
    let temp = Temp::new("compressed-br-first");
    let plain = text('p').into_bytes();
    let br11 = compress_br(&plain, 11);
    let br6 = compress_br(&plain, 6);
    assert!(br11.len() < plain.len());
    assert_ne!(br11, br6, "level 11 and level 6 must differ for this test");

    write_bytes(&temp, "pkg/app.js", &plain);
    write_bytes(&temp, "pkg/app.js.br", &br11);

    let router = app(&temp).into_router();
    let plain_answer = ask(router.clone(), Method::GET, "/_weave/app.js", &[]).await;
    for _ in 0..2 {
        let answer = ask(
            router.clone(),
            Method::GET,
            "/_weave/app.js",
            &[("accept-encoding", "br")],
        )
        .await;
        assert_eq!(answer.status, StatusCode::OK);
        assert_eq!(answer.header("content-encoding"), "br");
        assert_eq!(answer.header("vary"), "accept-encoding");
        assert_eq!(answer.header("content-length"), br11.len().to_string());
        assert_eq!(answer.body, br11);
        assert_eq!(answer.plain(), plain);
        for name in ["etag", "cache-control", "content-type"] {
            assert_eq!(answer.header(name), plain_answer.header(name), "{name}");
        }
    }

    let hash = "0123456789abcdef";
    let wasm = large_compressible();
    let wasm_br11 = compress_br(&wasm, 11);
    assert!(wasm_br11.len() < wasm.len());
    let hashed = Temp::new("compressed-br-hashed");
    write_bytes(&hashed, &format!("pkg/{hash}/app.js"), &plain);
    write_bytes(&hashed, &format!("pkg/{hash}/app.js.br"), &br11);
    write_bytes(&hashed, &format!("pkg/{hash}/app_bg.wasm"), &wasm);
    write_bytes(&hashed, &format!("pkg/{hash}/app_bg.wasm.br"), &wasm_br11);
    hashed.write(
        "pkg/weave-manifest.json",
        &format!(r#"{{"version":1,"package":"app","hash":"{hash}"}}"#),
    );
    let router = app(&hashed).into_router();
    let answer = ask(
        router,
        Method::GET,
        &format!("/_weave/{hash}/app_bg.wasm"),
        &[("accept-encoding", "br")],
    )
    .await;
    assert_eq!(answer.status, StatusCode::OK);
    assert_eq!(answer.header("content-encoding"), "br");
    assert_eq!(
        answer.header("cache-control"),
        "public, max-age=31536000, immutable"
    );
    assert_eq!(answer.body, wasm_br11);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn fifty_first_requests_get_the_brotli_file() {
    let temp = Temp::new("compressed-br-fifty");
    let plain = text('p').into_bytes();
    let br11 = compress_br(&plain, 11);
    assert_ne!(br11, compress_br(&plain, 6));
    write_bytes(&temp, "pkg/app.js", &plain);
    write_bytes(&temp, "pkg/app.js.br", &br11);

    let router = app(&temp).into_router();
    let asks: Vec<_> = (0..50)
        .map(|_| {
            let router = router.clone();
            tokio::spawn(async move {
                ask(
                    router,
                    Method::GET,
                    "/_weave/app.js",
                    &[("accept-encoding", "br")],
                )
                .await
            })
        })
        .collect();
    for task in asks {
        let answer = task.await.expect("a task");
        assert_eq!(answer.status, StatusCode::OK);
        assert_eq!(answer.header("content-encoding"), "br");
        assert_eq!(answer.body, br11);
    }
}

#[tokio::test]
async fn a_bad_brotli_file_is_never_sent_and_falls_back_to_level_6() {
    let small = text('p').into_bytes();
    let small_valid = compress_br(&small, 11);
    let small_ref = reference_br(&small, "small.js").await;
    let other_valid = compress_br(text('q').as_bytes(), 11);
    let mut small_extra = small_valid.clone();
    small_extra.push(0);
    let mut small_same_size = small_valid.clone();
    small_same_size.resize(small.len(), 0);
    let mut small_larger = small_valid.clone();
    small_larger.resize(small.len() + 10, 0);

    let cases = [
        ("other", Some(other_valid)),
        ("cut", Some(small_valid[..small_valid.len() - 1].to_vec())),
        ("extra", Some(small_extra)),
        ("garbage", Some(b"not brotli".to_vec())),
        ("same-size", Some(small_same_size)),
        ("larger", Some(small_larger)),
        ("folder", None),
    ];
    for (name, bad) in cases {
        let temp = Temp::new(&format!("compressed-bad-{name}"));
        write_bytes(&temp, "pkg/app.js", &small);
        match bad {
            Some(bytes) => write_bytes(&temp, "pkg/app.js.br", &bytes),
            None => fs::create_dir_all(temp.join("pkg/app.js.br")).expect("a folder"),
        }
        let router = app(&temp).into_router();
        let answer = ask(
            router,
            Method::GET,
            "/_weave/app.js",
            &[("accept-encoding", "br")],
        )
        .await;
        assert_eq!(answer.status, StatusCode::OK, "{name}");
        assert_eq!(answer.header("content-encoding"), "br", "{name}");
        assert_eq!(answer.plain(), small, "{name}");
        assert_eq!(answer.body, small_ref, "{name}");
    }

    let large = large_compressible();
    let large_valid = compress_br(&large, 11);
    assert!(large_valid.len() > 4096, "{}", large_valid.len());
    let mut large_extra = large_valid.clone();
    large_extra.extend_from_slice(b"extra");
    assert!(large_extra.len() < large.len());
    let large_ref = reference_br(&large, "large.js").await;
    let temp = Temp::new("compressed-bad-large-extra");
    write_bytes(&temp, "pkg/app.js", &large);
    write_bytes(&temp, "pkg/app.js.br", &large_extra);
    let router = app(&temp).into_router();
    let answer = ask(
        router,
        Method::GET,
        "/_weave/app.js",
        &[("accept-encoding", "br")],
    )
    .await;
    assert_eq!(answer.status, StatusCode::OK);
    assert_eq!(answer.header("content-encoding"), "br");
    assert_eq!(answer.plain(), large);
    assert_eq!(answer.body, large_ref);
}

#[tokio::test]
async fn a_client_with_only_gzip_gets_gzip_not_the_brotli_file() {
    let temp = Temp::new("compressed-br-gzip");
    let plain = text('p').into_bytes();
    let br11 = compress_br(&plain, 11);
    write_bytes(&temp, "pkg/app.js", &plain);
    write_bytes(&temp, "pkg/app.js.br", &br11);
    let router = app(&temp).into_router();
    let answer = ask(
        router,
        Method::GET,
        "/_weave/app.js",
        &[("accept-encoding", "gzip")],
    )
    .await;
    assert_eq!(answer.header("content-encoding"), "gzip");
    assert_eq!(answer.plain(), plain);
    assert_ne!(answer.body, br11);
}

#[tokio::test]
async fn a_public_file_does_not_use_a_brotli_file_beside_it() {
    let temp = Temp::new("compressed-br-public");
    let plain = text('a').into_bytes();
    let br11 = compress_br(&plain, 11);
    assert_ne!(br11, compress_br(&plain, 6));
    let ref_temp = Temp::new("compressed-br-public-ref");
    write_bytes(&ref_temp, "public/style.css", &plain);
    let expected = ask(
        app(&ref_temp).into_router(),
        Method::GET,
        "/style.css",
        &[("accept-encoding", "br")],
    )
    .await
    .body;

    write_bytes(&temp, "public/style.css", &plain);
    write_bytes(&temp, "public/style.css.br", &br11);
    let answer = ask(
        app(&temp).into_router(),
        Method::GET,
        "/style.css",
        &[("accept-encoding", "br")],
    )
    .await;
    assert_eq!(answer.header("content-encoding"), "br");
    assert_eq!(answer.plain(), plain);
    assert_ne!(answer.body, br11);
    assert_eq!(answer.body, expected);
}

#[tokio::test]
async fn without_compression_or_in_dev_mode_a_brotli_file_is_not_used() {
    let temp = Temp::new("compressed-br-off-dev");
    let plain = text('p').into_bytes();
    let br11 = compress_br(&plain, 11);
    assert_ne!(br11, compress_br(&plain, 6));
    write_bytes(&temp, "pkg/app.js", &plain);
    write_bytes(&temp, "pkg/app.js.br", &br11);

    let off = app(&temp).compression(false).into_router();
    let answer = ask(
        off,
        Method::GET,
        "/_weave/app.js",
        &[("accept-encoding", "br")],
    )
    .await;
    assert_eq!(answer.header("content-encoding"), "");
    assert_eq!(answer.body, plain);

    let dev = app(&temp).dev("1").into_router();
    let answer = ask(
        dev,
        Method::GET,
        "/_weave/app.js",
        &[("accept-encoding", "br")],
    )
    .await;
    assert_eq!(answer.header("content-encoding"), "br");
    assert_eq!(answer.header("content-length"), "");
    assert_eq!(answer.plain(), plain);
    assert_ne!(answer.body, br11);
}

#[tokio::test]
async fn head_and_304_with_a_brotli_file_stay_as_before() {
    let temp = Temp::new("compressed-br-head-304");
    let plain = text('p').into_bytes();
    let br11 = compress_br(&plain, 11);
    write_bytes(&temp, "pkg/app.js", &plain);
    write_bytes(&temp, "pkg/app.js.br", &br11);
    let router = app(&temp).into_router();
    let br = ("accept-encoding", "br");
    let got = ask(router.clone(), Method::GET, "/_weave/app.js", &[br]).await;
    assert_eq!(got.body, br11);
    let head = ask(router.clone(), Method::HEAD, "/_weave/app.js", &[br]).await;
    assert_eq!(head.status, StatusCode::OK);
    assert!(head.body.is_empty());
    assert_eq!(head.header("etag"), got.header("etag"));
    assert_eq!(head.header("content-encoding"), "br");
    assert_eq!(head.header("content-length"), "");
    let tag = ("if-none-match", got.header("etag"));
    let same = ask(router, Method::GET, "/_weave/app.js", &[br, tag]).await;
    assert_eq!(same.status, StatusCode::NOT_MODIFIED);
    assert!(same.body.is_empty());
    assert_eq!(same.header("content-encoding"), "");
    assert_eq!(same.header("etag"), got.header("etag"));
}

#[tokio::test]
async fn a_request_for_the_brotli_name_itself_serves_the_file() {
    let temp = Temp::new("compressed-br-direct");
    let plain = text('p').into_bytes();
    let br11 = compress_br(&plain, 11);
    write_bytes(&temp, "pkg/app.js", &plain);
    write_bytes(&temp, "pkg/app.js.br", &br11);
    let router = app(&temp).into_router();
    let answer = ask(
        router,
        Method::GET,
        "/_weave/app.js.br",
        &[("accept-encoding", "br")],
    )
    .await;
    assert_eq!(answer.status, StatusCode::OK);
    assert_eq!(answer.plain(), br11);
}

#[tokio::test]
async fn a_large_window_brotli_file_is_never_sent_and_falls_back_to_level_6() {
    let plain = text('p').into_bytes();
    let expected = reference_br(&plain, "lw.js").await;
    let params = brotli::enc::BrotliEncoderParams {
        quality: 11,
        lgwin: 30,
        large_window: true,
        ..Default::default()
    };
    let mut large_win = Vec::new();
    brotli::enc::BrotliCompress(&mut &plain[..], &mut large_win, &params).expect("brotli");
    assert!(large_win.len() < plain.len());

    let temp = Temp::new("compressed-br-large-window");
    write_bytes(&temp, "pkg/app.js", &plain);
    write_bytes(&temp, "pkg/app.js.br", &large_win);
    let answer = ask(
        app(&temp).into_router(),
        Method::GET,
        "/_weave/app.js",
        &[("accept-encoding", "br")],
    )
    .await;
    assert_eq!(answer.status, StatusCode::OK);
    assert_eq!(answer.header("content-encoding"), "br");
    assert_eq!(answer.plain(), plain);
    assert_eq!(answer.body, expected);
}

#[tokio::test]
async fn public_and_package_with_same_bytes_keep_their_own_entries() {
    let plain = text('p').into_bytes();
    let br11 = compress_br(&plain, 11);
    assert_ne!(br11, compress_br(&plain, 6));
    let expected = reference_br(&plain, "same.js").await;

    // Order 1: public first, then package with .br.
    let temp = Temp::new("compressed-same-public-first");
    write_bytes(&temp, "public/app.js", &plain);
    write_bytes(&temp, "pkg/app.js", &plain);
    write_bytes(&temp, "pkg/app.js.br", &br11);
    let router = app(&temp).into_router();
    let pub_answer = ask(
        router.clone(),
        Method::GET,
        "/app.js",
        &[("accept-encoding", "br")],
    )
    .await;
    let pkg_answer = ask(
        router,
        Method::GET,
        "/_weave/app.js",
        &[("accept-encoding", "br")],
    )
    .await;
    assert_eq!(pub_answer.body, expected);
    assert_eq!(pkg_answer.body, br11);

    // Order 2: package with .br first, then public.
    let temp = Temp::new("compressed-same-pkg-first");
    write_bytes(&temp, "public/app.js", &plain);
    write_bytes(&temp, "pkg/app.js", &plain);
    write_bytes(&temp, "pkg/app.js.br", &br11);
    let router = app(&temp).into_router();
    let pkg_answer = ask(
        router.clone(),
        Method::GET,
        "/_weave/app.js",
        &[("accept-encoding", "br")],
    )
    .await;
    let pub_answer = ask(router, Method::GET, "/app.js", &[("accept-encoding", "br")]).await;
    assert_eq!(pkg_answer.body, br11);
    assert_eq!(pub_answer.body, expected);
}

#[tokio::test]
async fn an_old_package_folder_without_brotli_does_not_hide_a_new_one_with_it() {
    let plain = text('p').into_bytes();
    let br11 = compress_br(&plain, 11);
    assert_ne!(br11, compress_br(&plain, 6));
    let expected = reference_br(&plain, "oldnew.js").await;
    let old_hash = "0000000000000001";
    let new_hash = "0000000000000002";

    let temp = Temp::new("compressed-old-new-pkg");
    write_bytes(&temp, &format!("pkg/{old_hash}/app.js"), &plain);
    write_bytes(&temp, &format!("pkg/{new_hash}/app.js"), &plain);
    write_bytes(&temp, &format!("pkg/{new_hash}/app.js.br"), &br11);
    write_bytes(&temp, &format!("pkg/{new_hash}/app_bg.wasm"), b"wasm");
    temp.write(
        "pkg/weave-manifest.json",
        &format!(r#"{{"version":1,"package":"app","hash":"{new_hash}","previous":"{old_hash}"}}"#),
    );
    let router = app(&temp).into_router();
    let old_answer = ask(
        router.clone(),
        Method::GET,
        &format!("/_weave/{old_hash}/app.js"),
        &[("accept-encoding", "br")],
    )
    .await;
    let new_answer = ask(
        router,
        Method::GET,
        &format!("/_weave/{new_hash}/app.js"),
        &[("accept-encoding", "br")],
    )
    .await;
    assert_eq!(old_answer.body, expected);
    assert_eq!(new_answer.body, br11);
}
