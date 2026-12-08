//! The files that the server sends as they are: the browser package below
//! `/_weave/`, and the static files of the app.

use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use axum::Router;
use axum::extract::Path as UrlPath;
use axum::http::StatusCode;
use axum::http::header::CONTENT_TYPE;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use percent_encoding::percent_decode_str;

pub(crate) fn router(dir: PathBuf) -> Router {
    let dir = Arc::new(dir);
    Router::new().route(
        "/_weave/{*file}",
        get(move |UrlPath(file): UrlPath<String>| {
            let dir = Arc::clone(&dir);
            async move {
                match read(&dir, &file).await {
                    Some(file) => file,
                    None => StatusCode::NOT_FOUND.into_response(),
                }
            }
        }),
    )
}

/// The static file of the app for the path of a URL, if there is one.
pub(crate) async fn public_file(dir: &Path, path: &str) -> Option<Response> {
    let file = percent_decode_str(path.strip_prefix('/')?)
        .decode_utf8()
        .ok()?;
    read(dir, &file).await
}

/// Reads `file` below `dir`. `file` is the decoded text from the URL.
async fn read(dir: &Path, file: &str) -> Option<Response> {
    let relative = Path::new(file);
    // Only plain names may follow the folder: no `..`, no root, no drive.
    // A name that starts with `.` is a hidden file; the server does not send it.
    let is_plain = relative.components().all(|component| match component {
        Component::Normal(name) => !name.to_string_lossy().starts_with('.'),
        _ => false,
    });
    if file.is_empty() || !is_plain || file.contains('\\') {
        return None;
    }
    let bytes = tokio::fs::read(dir.join(relative)).await.ok()?;
    Some(([(CONTENT_TYPE, content_type(relative))], bytes).into_response())
}

fn content_type(file: &Path) -> &'static str {
    match file.extension().and_then(|extension| extension.to_str()) {
        Some("js") => "text/javascript; charset=utf-8",
        Some("wasm") => "application/wasm",
        Some("css") => "text/css; charset=utf-8",
        Some("json") => "application/json",
        Some("html") => "text/html; charset=utf-8",
        Some("txt") => "text/plain; charset=utf-8",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("webp") => "image/webp",
        Some("ico") => "image/x-icon",
        Some("woff2") => "font/woff2",
        _ => "application/octet-stream",
    }
}
