//! The files that the server sends as they are: the browser package below
//! `/_weave/`, and the static files of the app.

use std::fs::Metadata;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::UNIX_EPOCH;

use axum::Router;
use axum::extract::Path as UrlPath;
use axum::http::header::{CONTENT_TYPE, ETAG, IF_NONE_MATCH};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use percent_encoding::percent_decode_str;

pub(crate) fn router(dir: PathBuf) -> Router {
    let dir = Arc::new(dir);
    Router::new().route(
        "/_weave/{*file}",
        get(move |UrlPath(file): UrlPath<String>, headers: HeaderMap| {
            let dir = Arc::clone(&dir);
            async move {
                match read(&dir, &file, &headers).await {
                    Some(file) => file,
                    None => StatusCode::NOT_FOUND.into_response(),
                }
            }
        }),
    )
}

/// The static file of the app for the path of a URL, if there is one.
/// `headers` are the headers of the request.
pub(crate) async fn public_file(dir: &Path, path: &str, headers: &HeaderMap) -> Option<Response> {
    let file = percent_decode_str(path.strip_prefix('/')?)
        .decode_utf8()
        .ok()?;
    read(dir, &file, headers).await
}

/// Reads `file` below `dir`. `file` is the decoded text from the URL.
///
/// A matching `if-none-match` returns 304 without reading the body. A wildcard
/// matches an existing file even if its metadata cannot provide an ETag.
async fn read(dir: &Path, file: &str, headers: &HeaderMap) -> Option<Response> {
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
    let path = dir.join(relative);
    let metadata = tokio::fs::metadata(&path).await.ok()?;
    if !metadata.is_file() {
        return None;
    }
    let tag = etag(&metadata);
    let mut response = if matches(headers, tag.as_ref()) {
        StatusCode::NOT_MODIFIED.into_response()
    } else {
        let bytes = tokio::fs::read(path).await.ok()?;
        ([(CONTENT_TYPE, content_type(relative))], bytes).into_response()
    };
    if let Some(tag) = tag {
        response.headers_mut().insert(ETAG, tag);
    }
    Some(response)
}

/// A weak tag from the size and the modification time of the file. It is
/// weak because the server can send the same file with different encodings.
/// A file system without a modification time gives no tag.
fn etag(metadata: &Metadata) -> Option<HeaderValue> {
    let modified = metadata.modified().ok()?;
    let since = modified.duration_since(UNIX_EPOCH).ok()?;
    let tag = format!("W/\"{:x}-{:x}\"", metadata.len(), since.as_nanos());
    HeaderValue::try_from(tag).ok()
}

/// Whether `if-none-match` of the request has `tag`, or is `*`. The
/// comparison is weak: `W/` does not count.
fn matches(headers: &HeaderMap, tag: Option<&HeaderValue>) -> bool {
    fn opaque(tag: &str) -> &str {
        let tag = tag.trim();
        tag.strip_prefix("W/").unwrap_or(tag)
    }
    let tag = tag.and_then(|value| value.to_str().ok()).map(opaque);
    headers
        .get_all(IF_NONE_MATCH)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .any(|candidate| candidate.trim() == "*" || Some(opaque(candidate)) == tag)
}

fn content_type(file: &Path) -> &'static str {
    match file.extension().and_then(|extension| extension.to_str()) {
        Some("js" | "mjs") => "text/javascript; charset=utf-8",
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unreadable_entity_tags_do_not_match_the_conditional_request() {
        let invalid = HeaderValue::from_bytes(b"\xff").unwrap();
        let mut headers = HeaderMap::new();
        headers.insert(IF_NONE_MATCH, invalid.clone());
        let tag = HeaderValue::from_static(r#"W/"version""#);
        assert!(!matches(&headers, Some(&tag)));
        headers.append(IF_NONE_MATCH, HeaderValue::from_static(r#""version""#));
        assert!(matches(&headers, Some(&tag)));
        assert!(!matches(&headers, Some(&invalid)));
        assert!(!matches(&headers, None));
        headers.insert(IF_NONE_MATCH, HeaderValue::from_static("*"));
        assert!(matches(&headers, None));
    }
}
