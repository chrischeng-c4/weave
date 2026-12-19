//! Shared router, HTTP, wasm32 bundle, and Chromium DOM helpers for browser tests.

use std::path::PathBuf;
use std::process::Command;
use std::sync::OnceLock;

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode, header};
use http_body_util::BodyExt;
use tower::ServiceExt;
use wasm_bindgen_cli_support::Bindgen;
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

/// Builds the real `wasm32` browser bundle once into a dedicated target
/// directory so Chromium tests on `/console` hydrate real Weave islands.
pub fn build_wasm_pkg() -> &'static PathBuf {
    static PKG_DIR: OnceLock<PathBuf> = OnceLock::new();
    PKG_DIR.get_or_init(|| {
        if let Ok(existing) = std::env::var("WEAVE_PKG_DIR") {
            let dir = PathBuf::from(existing);
            if dir.join("surface_showcase.js").exists()
                && dir.join("surface_showcase_bg.wasm").exists()
            {
                return dir;
            }
        }

        let target_dir = std::env::var_os("CARGO_TARGET_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/tmp/cargo-target/weave"))
            .join("surface-showcase-wasm");
        let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
        let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
        let status = Command::new(cargo)
            .args([
                "build",
                "--locked",
                "--lib",
                "--target",
                "wasm32-unknown-unknown",
                "--no-default-features",
                "--features",
                "hydrate",
                "--manifest-path",
            ])
            .arg(&manifest)
            .arg("--target-dir")
            .arg(&target_dir)
            .status()
            .expect("run cargo build for wasm32 surface-showcase");
        assert!(status.success(), "wasm32 build of surface-showcase failed");

        let wasm = target_dir.join("wasm32-unknown-unknown/debug/surface_showcase.wasm");
        let pkg_dir = target_dir.join("pkg");
        std::fs::create_dir_all(&pkg_dir).expect("create wasm pkg dir");
        // A manifest of `weave build` in this folder would hide the plain names.
        let _ = std::fs::remove_file(pkg_dir.join("weave-manifest.json"));
        Bindgen::new()
            .input_path(&wasm)
            .web(true)
            .expect("select web target")
            .out_name("surface_showcase")
            .typescript(false)
            .generate(&pkg_dir)
            .expect("generate wasm-bindgen glue");
        pkg_dir
    })
}

/// Dispatches a trusted keyboard press via CDP `Input.dispatchKeyEvent`.
pub async fn press_key(page: &Page, key: &str) {
    page.press(key).await;
}
