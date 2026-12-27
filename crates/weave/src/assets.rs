//! The files that the server sends as they are: the browser package below
//! `/_weave/`, and the static files of the app.

use std::fs::{File, Metadata};
use std::io::{ErrorKind, Read as _};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::UNIX_EPOCH;

use axum::Router;
use axum::body::Bytes;
use axum::extract::Path as UrlPath;
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE, ETAG, IF_NONE_MATCH};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use percent_encoding::percent_decode_str;
use serde::Deserialize;
use sha2::{Digest as _, Sha256};

use crate::compressed::StaticFile;

/// For a file whose name has the hash of its content.
pub(crate) const IMMUTABLE: &str = "public, max-age=31536000, immutable";

/// The file of `weave build` that names the folder of the package (ADR 0017).
const MANIFEST: &str = "weave-manifest.json";
const MANIFEST_LIMIT: u64 = 4096;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    version: u32,
    package: String,
    hash: String,
    previous: Option<String>,
}

/// The hash folder of `package` that the manifest of `dir` names. `None` means
/// the plain names. A manifest that cannot be used is reported without its
/// text, which nobody checked.
pub(crate) fn hash_folder(dir: &Path, package: &str) -> Option<String> {
    let path = dir.join(MANIFEST);
    match read_manifest(dir, &path, package) {
        Ok(hash) => hash,
        Err(reason) => {
            eprintln!(
                "weave: {}: {reason}; serving the plain names",
                path.display()
            );
            None
        }
    }
}

fn read_manifest(dir: &Path, path: &Path, package: &str) -> Result<Option<String>, &'static str> {
    const UNREADABLE: &str = "it cannot be read";
    match std::fs::metadata(path) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        // Opening a pipe would block the start.
        Ok(metadata) if metadata.is_file() => {}
        _ => return Err(UNREADABLE),
    }
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|file| file.take(MANIFEST_LIMIT + 1).read_to_end(&mut bytes))
        .map_err(|_| UNREADABLE)?;
    if bytes.len() as u64 > MANIFEST_LIMIT {
        return Err("it is too large");
    }
    // serde also reads a struct from an array; the manifest is an object.
    if bytes.trim_ascii_start().first() != Some(&b'{') {
        return Err("it is not a manifest of weave");
    }
    let manifest: Manifest =
        serde_json::from_slice(&bytes).map_err(|_| "it is not a manifest of weave")?;
    if manifest.version != 1 {
        return Err("its version is not known");
    }
    if manifest.package != package {
        return Err("it is for another package");
    }
    if !is_hash(&manifest.hash) || !manifest.previous.as_deref().is_none_or(is_hash) {
        return Err("it has a hash that is not valid");
    }
    let folder = dir.join(&manifest.hash);
    if ![format!("{package}.js"), format!("{package}_bg.wasm")]
        .iter()
        .all(|file| folder.join(file).is_file())
    {
        return Err("a file of its package is missing");
    }
    Ok(Some(manifest.hash))
}

/// The browser package. The files of the folder `hash` never change, so a
/// browser can keep them.
pub(crate) fn router(dir: PathBuf, hash: Option<String>) -> Router {
    let dir = Arc::new(dir);
    Router::new().route(
        "/_weave/{*file}",
        get(move |UrlPath(file): UrlPath<String>, headers: HeaderMap| {
            let dir = Arc::clone(&dir);
            let immutable = hash.as_deref().is_some_and(|hash| {
                Path::new(&file).components().next() == Some(Component::Normal(hash.as_ref()))
            });
            async move {
                match read(&dir, &file, &headers, true).await {
                    Some(mut file) => {
                        if immutable {
                            file.headers_mut()
                                .insert(CACHE_CONTROL, HeaderValue::from_static(IMMUTABLE));
                        }
                        file
                    }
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
    // A real file with exactly this name wins over a hashed name.
    if let Some(response) = read(dir, &file, headers, false).await {
        return Some(response);
    }
    for (plain, hash) in unhashed(&file).into_iter().flatten() {
        if let Some(response) = read_hashed(dir, &plain, hash, headers).await {
            return Some(response);
        }
    }
    None
}

/// The first 16 hex digits of the SHA-256 of `bytes`.
pub(crate) fn content_hash(bytes: &[u8]) -> String {
    Sha256::digest(bytes)[..8]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn is_hash(name: &str) -> bool {
    name.len() == 16 && name.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// `file` with `hash` before its last extension, or at its end without one.
pub(crate) fn hashed_name(file: &str, hash: &str) -> String {
    let start = file.rfind('/').map_or(0, |at| at + 1);
    match file[start..].rfind('.') {
        Some(at) if at > 0 && start + at + 1 < file.len() => {
            let (stem, extension) = file.split_at(start + at);
            format!("{stem}.{hash}{extension}")
        }
        _ => format!("{file}.{hash}"),
    }
}

/// The plain names that `file` can be a hashed name of, each with the hash:
/// `name.<hash>.ext` first, then `name.<hash>`.
fn unhashed(file: &str) -> [Option<(String, &str)>; 2] {
    let start = file.rfind('/').map_or(0, |at| at + 1);
    let (folder, name) = file.split_at(start);
    let with_extension = name.rsplit_once('.').and_then(|(rest, extension)| {
        let (stem, hash) = rest.rsplit_once('.')?;
        (is_hash(hash) && !stem.is_empty() && !extension.is_empty())
            .then(|| (format!("{folder}{stem}.{extension}"), hash))
    });
    let without = name.rsplit_once('.').and_then(|(stem, hash)| {
        (is_hash(hash) && !stem.is_empty()).then(|| (format!("{folder}{stem}"), hash))
    });
    [with_extension, without]
}

/// The answer for a hashed name: the present content of the plain file. It is
/// immutable only when these bytes have the hash `wanted` (ADR 0022).
async fn read_hashed(
    dir: &Path,
    plain: &str,
    wanted: &str,
    headers: &HeaderMap,
) -> Option<Response> {
    let path = public_path(dir, plain)?;
    if !tokio::fs::metadata(&path).await.ok()?.is_file() {
        return None;
    }
    let (bytes, hash) = tokio::task::spawn_blocking(move || {
        let bytes = std::fs::read(path).ok()?;
        let hash = content_hash(&bytes);
        Some((bytes, hash))
    })
    .await
    .ok()??;
    // From the content: two contents can have one size and one time.
    let tag = HeaderValue::try_from(format!("W/\"{hash}\"")).ok()?;
    let mut immutable = hash == wanted;
    let mut response = if matches(headers, Some(&tag)) {
        // `*` does not say which content the client has.
        immutable &= !headers.get_all(IF_NONE_MATCH).iter().any(|value| {
            value
                .to_str()
                .is_ok_and(|value| value.split(',').any(|one| one.trim() == "*"))
        });
        StatusCode::NOT_MODIFIED.into_response()
    } else {
        file_response(content_type(Path::new(plain)), bytes.into(), None)
    };
    let cache = if immutable { IMMUTABLE } else { "no-cache" };
    let headers = response.headers_mut();
    headers.insert(CACHE_CONTROL, HeaderValue::from_static(cache));
    headers.insert(ETAG, tag);
    Some(response)
}

/// Whether the server sends a file or a folder of this name: not a hidden one,
/// and not one with a `\`.
pub(crate) fn is_public_name(name: &str) -> bool {
    !name.starts_with('.') && !name.contains('\\')
}

/// The path of `file` below `dir`, when the server may send a file of that
/// name. `file` is the decoded text from the URL.
pub(crate) fn public_path(dir: &Path, file: &str) -> Option<PathBuf> {
    let relative = Path::new(file);
    // Only plain names may follow the folder: no `..`, no root, no drive.
    // A name that starts with `.` is a hidden file; the server does not send it.
    let is_plain = relative.components().all(|component| match component {
        Component::Normal(name) => is_public_name(&name.to_string_lossy()),
        _ => false,
    });
    (!file.is_empty() && is_plain).then(|| dir.join(relative))
}

/// Reads `file` below `dir`. `file` is the decoded text from the URL.
///
/// With `precompressed`, a `.br` file beside `file` can be served instead of
/// compressing it (ADR 0039).
///
/// A matching `if-none-match` returns 304 without reading the body. A wildcard
/// matches an existing file even if its metadata cannot provide an ETag.
async fn read(
    dir: &Path,
    file: &str,
    headers: &HeaderMap,
    precompressed: bool,
) -> Option<Response> {
    let relative = Path::new(file);
    let path = public_path(dir, file)?;
    let metadata = tokio::fs::metadata(&path).await.ok()?;
    if !metadata.is_file() {
        return None;
    }
    let tag = etag(&metadata);
    let mut response = if matches(headers, tag.as_ref()) {
        StatusCode::NOT_MODIFIED.into_response()
    } else {
        let brotli = precompressed.then(|| brotli_path(&path));
        let bytes = tokio::fs::read(path).await.ok()?;
        file_response(content_type(relative), bytes.into(), brotli)
    };
    if let Some(tag) = tag {
        response.headers_mut().insert(ETAG, tag);
    }
    Some(response)
}

fn brotli_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".br");
    PathBuf::from(name)
}

/// The answer with the bytes of a static file. They can be compressed one
/// time (ADR 0036).
fn file_response(content_type: &'static str, bytes: Bytes, brotli: Option<PathBuf>) -> Response {
    let mut response = ([(CONTENT_TYPE, content_type)], bytes.clone()).into_response();
    response
        .extensions_mut()
        .insert(StaticFile { bytes, brotli });
    response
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
pub(crate) fn matches(headers: &HeaderMap, tag: Option<&HeaderValue>) -> bool {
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
