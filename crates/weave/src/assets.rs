//! The browser package: the files below `/_weave/`.

use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use axum::Router;
use axum::extract::Path as UrlPath;
use axum::http::StatusCode;
use axum::http::header::CONTENT_TYPE;
use axum::response::{IntoResponse, Response};
use axum::routing::get;

pub(crate) fn router(dir: PathBuf) -> Router {
    let dir = Arc::new(dir);
    Router::new().route(
        "/_weave/{*file}",
        get(move |UrlPath(file): UrlPath<String>| {
            let dir = Arc::clone(&dir);
            async move { serve_file(&dir, &file).await }
        }),
    )
}

async fn serve_file(dir: &Path, file: &str) -> Response {
    let relative = Path::new(file);
    // Only plain names may follow the folder: no `..`, no root, no drive.
    let is_plain = relative
        .components()
        .all(|component| matches!(component, Component::Normal(_)));
    if !is_plain || file.contains('\\') {
        return StatusCode::NOT_FOUND.into_response();
    }
    match tokio::fs::read(dir.join(relative)).await {
        Ok(bytes) => ([(CONTENT_TYPE, content_type(relative))], bytes).into_response(),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

fn content_type(file: &Path) -> &'static str {
    match file.extension().and_then(|extension| extension.to_str()) {
        Some("js") => "text/javascript; charset=utf-8",
        Some("wasm") => "application/wasm",
        Some("css") => "text/css; charset=utf-8",
        Some("json") => "application/json",
        Some("html") => "text/html; charset=utf-8",
        _ => "application/octet-stream",
    }
}
