//! Shared router, HTTP, wasm32 bundle, and Chromium DOM helpers for browser tests.

use std::path::PathBuf;
use std::process::Command;
use std::sync::OnceLock;

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode, header};
use http_body_util::BodyExt;
use tower::ServiceExt;
use weave_browser_test::Page;

pub fn app_router() -> Router {
    surface_showcase::server::server().into_router()
}

pub fn nested_router(prefix: &str) -> Router {
    surface_showcase::server::server_with_base_path(prefix).into_router()
}

pub async fn send(router: &Router, req: Request<Body>) -> (StatusCode, HeaderMap, String) {
    let resp = router.clone().oneshot(req).await.expect("router response");
    let status = resp.status();
    let headers = resp.headers().clone();
    let bytes = resp
        .into_body()
        .collect()
        .await
        .expect("response body")
        .to_bytes();
    let body = String::from_utf8(bytes.to_vec()).expect("utf-8 body");
    (status, headers, body)
}

fn form_encode(fields: &[(&str, &str)]) -> String {
    let mut out = String::new();
    for (idx, (k, v)) in fields.iter().enumerate() {
        if idx > 0 {
            out.push('&');
        }
        for (part_idx, part) in [k, v].into_iter().enumerate() {
            if part_idx == 1 {
                out.push('=');
            }
            for byte in part.as_bytes() {
                match byte {
                    b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                        out.push(*byte as char);
                    }
                    b' ' => out.push('+'),
                    other => out.push_str(&format!("%{other:02X}")),
                }
            }
        }
    }
    out
}

pub fn post_form(
    uri: &str,
    fields: &[(&str, &str)],
    extra_headers: &[(&str, &str)],
) -> Request<Body> {
    let mut builder = Request::builder()
        .method("POST")
        .uri(uri)
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
    for (k, v) in extra_headers {
        builder = builder.header(*k, *v);
    }
    builder
        .body(Body::from(form_encode(fields)))
        .expect("valid POST request")
}

/// Checks that rendered HTML has no inline `on...=` event handler attributes.
pub fn contains_inline_event_attr(html: &str) -> bool {
    let lower = html.to_ascii_lowercase();
    let mut in_tag = false;
    let bytes = lower.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'<' => in_tag = true,
            b'>' => in_tag = false,
            b' ' | b'\t' | b'\n' | b'\r' if in_tag => {
                let mut j = i + 1;
                while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                    j += 1;
                }
                if j + 3 < bytes.len() && &bytes[j..j + 2] == b"on" {
                    let mut k = j + 2;
                    while k < bytes.len() && bytes[k].is_ascii_alphabetic() {
                        k += 1;
                    }
                    if k > j + 2 && k < bytes.len() && bytes[k] == b'=' {
                        return true;
                    }
                }
            }
            _ => {}
        }
        i += 1;
    }
    false
}

/// Builds the browser package once with `weave build --release`, so that the
/// Chromium and Firefox tests hydrate the file that a deployment serves.
pub fn build_wasm_pkg() -> &'static PathBuf {
    static PKG_DIR: OnceLock<PathBuf> = OnceLock::new();
    PKG_DIR.get_or_init(|| {
        if let Ok(existing) = std::env::var("WEAVE_PKG_DIR") {
            let dir = PathBuf::from(existing);
            if dir.join("weave-manifest.json").exists() {
                return dir;
            }
        }

        let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
        let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
        let status = Command::new(&cargo)
            .args(["run", "--locked", "-p", "weave-cli", "--", "build"])
            .args(["--release", "--locked", "--wasm-opt", "require"])
            .arg("--manifest-path")
            .arg(&manifest)
            // `scripts/check-browser.py` reads the result lines on stdout.
            .stdout(std::io::stderr())
            .status()
            .expect("run weave build for surface-showcase");
        assert!(status.success(), "weave build of surface-showcase failed");

        let output = Command::new(&cargo)
            .args(["metadata", "--format-version", "1", "--no-deps"])
            .arg("--manifest-path")
            .arg(&manifest)
            .output()
            .expect("run cargo metadata");
        let metadata: serde_json::Value =
            serde_json::from_slice(&output.stdout).expect("read cargo metadata");
        let target = metadata["target_directory"]
            .as_str()
            .expect("a target folder");
        PathBuf::from(target).join("weave/surface-showcase/pkg")
    })
}

/// The size of the WebAssembly file of the package.
pub fn wasm_size() -> u64 {
    let pkg = build_wasm_pkg();
    let manifest = std::fs::read(pkg.join("weave-manifest.json")).expect("a manifest");
    let manifest: serde_json::Value = serde_json::from_slice(&manifest).expect("a JSON manifest");
    let hash = manifest["hash"].as_str().expect("a hash");
    std::fs::metadata(pkg.join(hash).join("surface_showcase_bg.wasm"))
        .expect("the WebAssembly file")
        .len()
}

/// Dispatches a trusted keyboard press via CDP `Input.dispatchKeyEvent`.
pub async fn press_key(page: &Page, key: &str) {
    page.press(key).await;
}
