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
