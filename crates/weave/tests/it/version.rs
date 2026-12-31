//! `App::version`: what the server tells a page about its version (ADR 0026).

use std::fs;

use axum::body::Body;
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE, LOCATION, SET_COOKIE};
use axum::http::{HeaderMap, Request, StatusCode};
use axum::middleware::{self, Next};
use axum::response::IntoResponse;
use http_body_util::BodyExt;
use tower::ServiceExt;
use weave::{App, Version, View, view};

use crate::static_export::{Temp, names};

fn layout(page: View) -> View {
    view! {
        <html lang="en">
            <head><meta charset="utf-8"/><title>"Site"</title></head>
            <body>{page}</body>
        </html>
    }
}

async fn page() -> View {
    view! { <h1>"Home"</h1> }
}

fn app() -> App {
    App::new().layout(layout).route("/", |_| page())
}

struct Answer {
    status: StatusCode,
    headers: HeaderMap,
    body: String,
}

async fn get(app: App, path: &str) -> Answer {
    let request = Request::get(path).body(Body::empty()).expect("a request");
    let response = app.into_router().oneshot(request).await.expect("an answer");
    let (parts, body) = response.into_parts();
    let body = body.collect().await.expect("a body").to_bytes();
    Answer {
        status: parts.status,
        headers: parts.headers,
        body: String::from_utf8_lossy(&body).into_owned(),
    }
}

/// The `content` of the `<meta name="weave-version">`.
fn meta(html: &str) -> Option<&str> {
    let start = "<meta name=\"weave-version\" content=\"";
    let rest = &html[html.find(start)? + start.len()..];
    Some(&rest[..rest.find('"')?])
}

fn hex16(text: &str) -> bool {
    text.len() == 16 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

#[tokio::test]
async fn an_app_without_a_version_has_no_element_and_no_route() {
    assert_eq!(meta(&get(app(), "/").await.body), None);
    let answer = get(app(), "/_weave/version.txt").await;
    assert_eq!(answer.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_version_of_the_app_is_in_the_head_and_at_its_route() {
    let versioned = || app().version(Version::new("2026-12-20.3"));
    let html = get(versioned(), "/").await.body;
    assert_eq!(meta(&html), Some("2026-12-20.3"));
    assert!(
        html.find("weave-version") < html.find("</head>"),
        "in the head: {html}"
    );
    let answer = get(versioned(), "/_weave/version.txt").await;
    assert_eq!(answer.status, StatusCode::OK);
    assert_eq!(answer.body, "2026-12-20.3");
    assert_eq!(answer.headers[CONTENT_TYPE], "text/plain; charset=utf-8");
    assert_eq!(answer.headers[CACHE_CONTROL], "no-store");
    assert_eq!(answer.headers["x-content-type-options"], "nosniff");
    assert!(!answer.headers.contains_key(SET_COOKIE));
}

#[tokio::test]
async fn the_route_is_under_a_nested_base_path() {
    let nested = || app().base_path_nested("/base").version(Version::new("7"));
    let answer = get(nested(), "/base/_weave/version.txt").await;
    assert_eq!((answer.status, answer.body.as_str()), (StatusCode::OK, "7"));
    assert_eq!(meta(&get(nested(), "/base").await.body), Some("7"));
    let behind_proxy = app().base_path("/base").version(Version::new("7"));
    let answer = get(behind_proxy, "/_weave/version.txt").await;
    assert_eq!(answer.body, "7");
}

#[tokio::test]
async fn a_text_that_is_not_safe_turns_the_version_off() {
    for text in ["", "a b", "\"><script>", &"a".repeat(65)] {
        let versioned = || app().version(Version::new(text));
        assert_eq!(meta(&get(versioned(), "/").await.body), None, "{text:?}");
        let answer = get(versioned(), "/_weave/version.txt").await;
        assert_eq!(answer.status, StatusCode::NOT_FOUND, "{text:?}");
    }
}

#[tokio::test]
async fn the_development_mode_has_no_version() {
    let dev = || app().version(Version::build()).dev("1");
    assert_eq!(meta(&get(dev(), "/").await.body), None);
    let answer = get(dev(), "/_weave/version.txt").await;
    assert_eq!(answer.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn the_route_goes_through_the_middleware_of_the_app() {
    let guarded = app().version(Version::new("1")).middleware(|router| {
        router.layer(middleware::from_fn(
            |_: axum::extract::Request, _: Next| async {
                (StatusCode::FOUND, [(LOCATION, "/login")]).into_response()
            },
        ))
    });
    let answer = get(guarded, "/_weave/version.txt").await;
    assert_eq!(answer.status, StatusCode::FOUND);
}

/// A package folder with the manifest of `weave build`.
fn package(temp: &Temp, folder: &str, hash: &str) {
    temp.write(&format!("{folder}/{hash}/demo.js"), "export default 1;");
    temp.write(&format!("{folder}/{hash}/demo_bg.wasm"), "wasm");
    temp.write(
        &format!("{folder}/weave-manifest.json"),
        &format!("{{\"version\":1,\"package\":\"demo\",\"hash\":\"{hash}\"}}"),
    );
}

#[tokio::test]
async fn the_version_of_the_build_changes_with_the_browser_package() {
    let temp = Temp::new("version-build");
    package(&temp, "one", "0123456789abcdef");
    package(&temp, "two", "fedcba9876543210");
    let versioned = |folder: &str| {
        app()
            .package("demo")
            .package_dir(temp.join(folder))
            .version(Version::build())
    };
    let first = get(versioned("one"), "/_weave/version.txt").await.body;
    assert!(hex16(&first), "{first:?}");
    // Another server with the same program and package.
    let again = get(versioned("one"), "/").await.body;
    assert_eq!(meta(&again), Some(first.as_str()));
    let other = get(versioned("two"), "/_weave/version.txt").await.body;
    assert!(hex16(&other), "{other:?}");
    assert_ne!(other, first);
}

#[tokio::test]
async fn a_static_export_writes_the_same_version_as_its_pages() {
    let temp = Temp::new("version-export");
    fs::create_dir(temp.join("public")).expect("public");
    app()
        .public_dir(temp.join("public"))
        .version(Version::build())
        .export(temp.join("out"))
        .await
        .expect("the export");
    assert!(names(&temp.join("out")).contains(&"_weave/version.txt".to_owned()));
    let version = temp.read("out/_weave/version.txt");
    assert!(hex16(&version), "{version:?}");
    assert_eq!(meta(&temp.read("out/index.html")), Some(version.as_str()));
}

#[tokio::test]
async fn a_static_export_without_a_version_writes_no_file() {
    let temp = Temp::new("version-none");
    fs::create_dir(temp.join("public")).expect("public");
    app()
        .public_dir(temp.join("public"))
        .export(temp.join("out"))
        .await
        .expect("the export");
    assert!(!temp.join("out/_weave/version.txt").exists());
}

#[tokio::test]
async fn a_static_export_stops_for_a_version_that_is_not_safe() {
    let temp = Temp::new("version-bad");
    fs::create_dir(temp.join("public")).expect("public");
    let error = app()
        .public_dir(temp.join("public"))
        .version(Version::new("a b"))
        .export(temp.join("out"))
        .await
        .expect_err("the export");
    assert!(
        error.problems().iter().any(|line| line.contains("version")),
        "{error}"
    );
}

#[tokio::test]
async fn review_public_file_conflict() {
    let temp = Temp::new("version-conflict");
    temp.write("public/_weave/version.txt", "mine");
    let result = app()
        .public_dir(temp.join("public"))
        .version(Version::new("1"))
        .export(temp.join("out"))
        .await;
    eprintln!("CONFLICT: {:?}", result.as_ref().map_err(|e| e.to_string()));
    eprintln!("FILE: {}", temp.read("out/_weave/version.txt"));
}

#[tokio::test]
async fn review_head_and_nohead() {
    let request = Request::head("/_weave/version.txt").body(Body::empty()).expect("r");
    let r = app().version(Version::new("1")).into_router().oneshot(request).await.expect("a");
    eprintln!("HEAD: {} {:?}", r.status(), r.headers());
    async fn p() -> View { view! { <h1>"x"</h1> } }
    let a = App::new().route("/", |_| p()).version(Version::new("1"));
    eprintln!("NOHEAD: {}", get(a, "/").await.body);
}
