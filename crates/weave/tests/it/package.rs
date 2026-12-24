//! The browser package with a content hash (ADR 0017): what the server reads
//! from the manifest, which names the page loads and which headers it sends.

use std::path::{Path, PathBuf};
use std::process::Command;

use axum::body::Body;
use axum::http::header::{ACCEPT_ENCODING, CACHE_CONTROL, CONTENT_ENCODING, ETAG, IF_NONE_MATCH};
use axum::http::{Request, StatusCode};
use hello::islands::swap::{SwapProbe, SwapProbeProps};
use http_body_util::BodyExt;
use tower::ServiceExt;
use weave::{App, Csp, Security, View, view};

use super::{fetch, send, text};

pub(super) const HASH: &str = "0123456789abcdef";
pub(super) const PREVIOUS: &str = "fedcba9876543210";
const IMMUTABLE: &str = "public, max-age=31536000, immutable";

/// A package folder of `hello`: a hash folder, the one before it and plain files.
pub(super) struct Pkg(pub(super) PathBuf);

impl Pkg {
    fn new(case: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("weave-pkg-{case}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for folder in [HASH, PREVIOUS, ""] {
            let folder = dir.join(folder);
            std::fs::create_dir_all(&folder).expect("the folder can be made");
            std::fs::write(folder.join("hello.js"), "export default 1;".repeat(8))
                .expect("the file can be written");
            std::fs::write(folder.join("hello_bg.wasm"), b"\0asm\x01\0\0\0".repeat(8))
                .expect("the file can be written");
        }
        std::fs::create_dir_all(dir.join(HASH).join("snippets")).expect("the folder can be made");
        std::fs::write(dir.join(HASH).join("snippets/a.js"), "let a;")
            .expect("the file can be written");
        std::fs::write(dir.join(HASH).join(".secret"), "s").expect("the file can be written");
        Self(dir)
    }

    pub(super) fn with_manifest(case: &str) -> Self {
        let pkg = Self::new(case);
        pkg.manifest(&format!(
            r#"{{"version":1,"package":"hello","hash":"{HASH}","previous":"{PREVIOUS}"}}"#
        ));
        pkg
    }

    pub(super) fn manifest(&self, text: &str) {
        std::fs::write(self.0.join("weave-manifest.json"), text).expect("the file can be written");
    }

    fn app(&self) -> App {
        hello::app().package_dir(&self.0)
    }
}

impl Drop for Pkg {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn loader(prefix: &str, folder: &str) -> String {
    format!(
        "<script type=\"module\">import init from \"{prefix}/_weave/{folder}hello.js\";\
         init({{module_or_path:\"{prefix}/_weave/{folder}hello_bg.wasm\"}});</script>"
    )
}

async fn assert_plain_names(app: App, case: &str) {
    let (status, _, body) = send(app, "/counter").await;
    assert_eq!(status, StatusCode::OK, "{case}");
    assert!(body.contains(&loader("", "")), "{case}: {body}");
}

#[tokio::test]
async fn the_loader_uses_the_hash_folder_of_the_manifest() {
    let pkg = Pkg::with_manifest("loader");
    let folder = format!("{HASH}/");
    let (_, _, body) = send(pkg.app(), "/counter").await;
    assert!(body.contains(&loader("", &folder)), "{body}");

    let (_, _, body) = send(pkg.app().base_path("/prefix"), "/counter").await;
    assert!(body.contains(&loader("/prefix", &folder)), "{body}");
    let (_, _, body) = send(pkg.app().base_path_nested("/prefix"), "/prefix/counter").await;
    assert!(body.contains(&loader("/prefix", &folder)), "{body}");

    // A page without an island still has no script.
    let (_, _, body) = send(pkg.app(), "/about").await;
    assert!(!body.contains("<script"), "{body}");
}

#[tokio::test]
async fn the_policy_has_the_hash_of_the_loader_with_the_hash_folder() {
    let pkg = Pkg::with_manifest("csp");
    let secure = |app: App| app.security(Security::new().csp(Csp::new()));
    let (_, headers, _) = send(secure(pkg.app()), "/counter").await;
    let with_hash = headers["content-security-policy"].clone();
    let plain = Pkg::new("csp-plain");
    let (_, headers, _) = send(secure(plain.app()), "/counter").await;
    assert_ne!(headers["content-security-policy"], with_hash);
    assert!(
        with_hash
            .to_str()
            .expect("the header is text")
            .contains("'wasm-unsafe-eval'")
    );
}

#[tokio::test]
async fn only_the_files_of_the_hash_folder_are_immutable() {
    let pkg = Pkg::with_manifest("cache");
    for file in ["hello.js", "hello_bg.wasm", "snippets/a.js"] {
        let path = format!("/_weave/{HASH}/{file}");
        let (status, headers, _) = fetch(pkg.app(), &path, &[]).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        assert_eq!(text(&headers, CACHE_CONTROL), IMMUTABLE, "{path}");
        let tag = text(&headers, ETAG).to_owned();
        assert!(!tag.is_empty(), "{path}");
        let request = [(IF_NONE_MATCH.as_str(), tag.as_str())];
        let (status, headers, body) = fetch(pkg.app(), &path, &request).await;
        assert_eq!(status, StatusCode::NOT_MODIFIED, "{path}");
        assert_eq!(text(&headers, CACHE_CONTROL), IMMUTABLE, "{path}");
        assert!(body.is_empty(), "{path}");
    }

    let path = format!("/_weave/{HASH}/hello_bg.wasm");
    let request = [(ACCEPT_ENCODING.as_str(), "gzip")];
    let (_, headers, _) = fetch(pkg.app(), &path, &request).await;
    assert_eq!(text(&headers, CONTENT_ENCODING), "gzip");
    assert_eq!(text(&headers, CACHE_CONTROL), IMMUTABLE);

    let (status, headers, _) =
        fetch(pkg.app().base_path_nested("/p"), &format!("/p{path}"), &[]).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(text(&headers, CACHE_CONTROL), IMMUTABLE);

    for path in [
        "/_weave/hello.js".to_owned(),
        "/_weave/weave-manifest.json".to_owned(),
        format!("/_weave/{PREVIOUS}/hello.js"),
    ] {
        let (status, headers, _) = fetch(pkg.app(), &path, &[]).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        assert!(!headers.contains_key(CACHE_CONTROL), "{path}");
        assert!(headers.contains_key(ETAG), "{path}");
    }
}

#[tokio::test]
async fn a_missing_or_refused_file_of_the_hash_folder_is_not_immutable() {
    let pkg = Pkg::with_manifest("missing");
    for path in [
        format!("/_weave/{HASH}/missing.js"),
        format!("/_weave/{HASH}"),
        format!("/_weave/{HASH}/snippets"),
        format!("/_weave/{HASH}/.secret"),
        format!("/_weave/{HASH}/%2E%2E/hello.js"),
    ] {
        let (status, headers, _) = fetch(pkg.app(), &path, &[]).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
        assert!(!headers.contains_key(CACHE_CONTROL), "{path}");
    }
}

#[tokio::test]
async fn a_bad_manifest_gives_the_plain_names() {
    let evil = "</script><script>alert(1)</script>";
    let entry = |hash: &str| format!(r#"{{"version":1,"package":"hello","hash":"{hash}"}}"#);
    let cases = [
        String::new(),
        "not json".to_owned(),
        "[]".to_owned(),
        r#"{"version":1,"package":"hello"}"#.to_owned(),
        format!(r#"{{"version":2,"package":"hello","hash":"{HASH}"}}"#),
        format!(r#"{{"version":1,"package":"other","hash":"{HASH}"}}"#),
        format!(r#"{{"version":1,"package":"hello","hash":"{HASH}","x":1}}"#),
        format!(r#"{{"version":1,"package":"hello","hash":"{HASH}","previous":"{evil}"}}"#),
        format!("{}{}", entry(HASH), " ".repeat(5000)),
        entry(&HASH.to_uppercase()),
        entry(&HASH[1..]),
        entry(&format!("{HASH}0")),
        entry("../0123456789abc"),
        entry(evil),
        // Well formed, but the folder is not there.
        entry("aaaaaaaaaaaaaaaa"),
    ];
    let pkg = Pkg::new("bad");
    for manifest in cases {
        pkg.manifest(&manifest);
        assert_plain_names(pkg.app(), &manifest).await;
        let (_, headers, _) = fetch(pkg.app(), &format!("/_weave/{HASH}/hello.js"), &[]).await;
        assert!(!headers.contains_key(CACHE_CONTROL), "{manifest}");
    }

    pkg.manifest(&entry(HASH));
    std::fs::remove_file(pkg.0.join(HASH).join("hello_bg.wasm")).expect("the file can be removed");
    assert_plain_names(pkg.app(), "no wasm file").await;

    let manifest = pkg.0.join("weave-manifest.json");
    std::fs::remove_file(&manifest).expect("the file can be removed");
    std::fs::create_dir(&manifest).expect("the folder can be made");
    assert_plain_names(pkg.app(), "a folder as manifest").await;
}

#[tokio::test]
async fn the_development_mode_ignores_a_manifest() {
    let pkg = Pkg::with_manifest("dev");
    assert_plain_names(pkg.app().dev("1"), "dev").await;
    let (_, headers, _) = fetch(pkg.app().dev("1"), &format!("/_weave/{HASH}/hello.js"), &[]).await;
    assert!(!headers.contains_key(CACHE_CONTROL));
}

/// The server says why it does not use a manifest, without the text of it.
#[test]
fn a_bad_manifest_is_reported_on_standard_error() {
    const CHILD: &str = "WEAVE_PKG_TEST_CHILD";
    if let Some(dir) = std::env::var_os(CHILD) {
        let _ = hello::app().package_dir(Path::new(&dir)).into_router();
        return;
    }
    let pkg = Pkg::new("stderr");
    let run = || {
        let out = Command::new(std::env::current_exe().expect("the test program"))
            .env(CHILD, &pkg.0)
            .args([
                "--exact",
                "package::a_bad_manifest_is_reported_on_standard_error",
            ])
            .arg("--nocapture")
            .output()
            .expect("the test program runs");
        assert!(out.status.success(), "{out:?}");
        String::from_utf8_lossy(&out.stderr).into_owned()
    };
    assert!(
        !run().contains("weave-manifest.json"),
        "no manifest is silent"
    );
    pkg.manifest(r#"{"version":1,"package":"hello","hash":"SECRET-TEXT"}"#);
    let error = run();
    assert!(
        error.contains("weave-manifest.json") && error.contains("plain names"),
        "{error}"
    );
    assert!(!error.contains("SECRET-TEXT"), "{error}");
}

/// The answer to a form that brings the first island has the same loader.
#[tokio::test]
async fn an_answer_with_the_first_island_uses_the_hash_folder() {
    let pkg = Pkg::with_manifest("late");
    let app = || {
        App::new()
            .package("hello")
            .with_islands()
            .package_dir(&pkg.0)
            .route("/start", |_| async { form_page(None) })
            .action("/start", |_| async {
                form_page(Some(view! { <SwapProbe/> }))
            })
    };
    let request = Request::builder()
        .method("POST")
        .uri("/start")
        .header("content-type", "application/x-www-form-urlencoded")
        .header("sec-fetch-site", "same-origin")
        .body(Body::empty())
        .expect("the request is valid");
    let response = app()
        .into_router()
        .oneshot(request)
        .await
        .expect("the router does not fail");
    let body = response
        .into_body()
        .collect()
        .await
        .expect("the body can be read")
        .to_bytes();
    let body = String::from_utf8_lossy(&body);
    assert!(body.contains(&loader("", &format!("{HASH}/"))), "{body}");
}

fn form_page(island: Option<View>) -> View {
    view! {
        <html><head><title>"Start"</title></head><body>
            <main><form method="post"><button>"Send"</button></form>{island}</main>
        </body></html>
    }
}
