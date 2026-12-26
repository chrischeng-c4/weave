//! Parse request data and enforce origin, deadline and body limits for POST.

use super::{Shared, deadline, multipart};
use crate::asset_url::{Log, Scope};
use crate::page::{Form, PageRequest};
use crate::server_fn::{ServerFnError, ServerFnHandler};
use crate::site::Site;
use axum::body::to_bytes;
use axum::extract::{RawPathParams, Request};
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use axum::http::{Extensions, HeaderMap, HeaderValue, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use futures_util::FutureExt;
use std::collections::HashMap;
use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use tokio::time::Instant;

/// The request that a page function gets.
pub(super) fn page_request(
    uri: &Uri,
    params: HashMap<String, String>,
    query: HashMap<String, String>,
    headers: HeaderMap,
    shared: &Shared,
    extensions: Extensions,
    form: Form,
) -> PageRequest {
    PageRequest {
        path: uri.path().to_owned(),
        base_path: shared.base_path.clone(),
        params,
        query,
        headers,
        state: Arc::clone(&shared.state),
        // Only the static export puts a log there.
        assets: Scope::new(Arc::clone(&shared.assets), extensions.get::<Log>().cloned()),
        extensions: Arc::new(extensions),
        form: Arc::new(form),
        sessions: shared.sessions.clone(),
    }
}

pub(super) fn params_of(params: &RawPathParams) -> HashMap<String, String> {
    params
        .iter()
        .map(|(name, value)| (name.to_owned(), value.to_owned()))
        .collect()
}

/// Whether a request that can change data comes from this site: see
/// [`crate::Security::no_origin_check`]. The form actions, the server functions
/// and the routes of `App::api` all ask here. `what` is for the log.
pub(super) fn from_this_site(shared: &Shared, headers: &HeaderMap, uri: &Uri, what: &str) -> bool {
    let site = shared.site.as_ref().map(Site::origin);
    match shared.security.check_origin(headers, uri, site) {
        Ok(()) => true,
        Err(reason) => {
            eprintln!("weave: {}: {what} is refused: {reason}", uri.path());
            false
        }
    }
}

/// A plain answer for a post that the server does not pass to the action.
fn refuse(status: StatusCode, text: &'static str) -> Box<Response> {
    Box::new((status, text).into_response())
}

/// Whether the error of the body reader is the size limit. The limit is a
/// cause of the error, not the error itself.
fn too_large(error: &axum::Error) -> bool {
    let mut source: Option<&(dyn std::error::Error + 'static)> = Some(error);
    while let Some(error) = source {
        if error.is::<http_body_util::LengthLimitError>() {
            return true;
        }
        source = error.source();
    }
    false
}

/// The most fields of a urlencoded form.
const FIELD_LIMIT: usize = 10_000;

/// Whether a urlencoded body has more fields than the limit. It counts before
/// anything is collected. An empty piece between two `&` is not a field.
fn too_many_fields(body: &[u8]) -> bool {
    body.split(|&byte| byte == b'&')
        .filter(|piece| !piece.is_empty())
        .nth(FIELD_LIMIT)
        .is_some()
}

/// The encoding of a form post.
enum Encoding<'a> {
    Urlencoded,
    /// With the whole `content-type`, which holds the boundary.
    Multipart(&'a str),
}

/// The encoding that the `content-type` names, without its parameters.
fn encoding(headers: &HeaderMap) -> Option<Encoding<'_>> {
    let value = headers.get(CONTENT_TYPE)?.to_str().ok()?;
    let kind = value.split(';').next()?.trim();
    if kind.eq_ignore_ascii_case("application/x-www-form-urlencoded") {
        Some(Encoding::Urlencoded)
    } else if kind.eq_ignore_ascii_case("multipart/form-data") {
        Some(Encoding::Multipart(value))
    } else {
        None
    }
}

/// Whether the `content-type` is JSON: the type, without its parameters.
fn is_json(headers: &HeaderMap) -> bool {
    headers
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .is_some_and(|kind| kind.trim().eq_ignore_ascii_case("application/json"))
}

/// An error of weave as JSON.
pub(super) fn json_error(error: ServerFnError) -> Response {
    let status = StatusCode::from_u16(error.status()).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    let body = serde_json::to_vec(&error)
        .unwrap_or_else(|_| b"{\"status\":500,\"message\":\"internal server error\"}".to_vec());
    (
        status,
        [
            (CONTENT_TYPE, HeaderValue::from_static("application/json")),
            (CACHE_CONTROL, HeaderValue::from_static("no-store")),
        ],
        body,
    )
        .into_response()
}

/// Handles a `POST /_weave/fn/<name>` server function invocation.
pub(super) async fn respond_server_fn(
    handler: &ServerFnHandler,
    shared: &Shared,
    uri: &Uri,
    query: HashMap<String, String>,
    headers: HeaderMap,
    request: Request,
) -> Response {
    let deadline = deadline(shared.timeout);
    if !from_this_site(shared, &headers, uri, "the server function call") {
        return json_error(ServerFnError::forbidden(
            "this request does not come from this site",
        ));
    }
    if !is_json(&headers) {
        return json_error(ServerFnError::with_status(
            415,
            "the body must be application/json",
        ));
    }
    let (parts, body) = request.into_parts();
    let read = to_bytes(body, shared.body_limit);
    let bytes = match deadline {
        Some(deadline) => match tokio::time::timeout_at(deadline, read).await {
            Ok(result) => result,
            Err(_) => {
                return json_error(ServerFnError::with_status(408, "the body came too slowly"));
            }
        },
        None => read.await,
    };
    let bytes = match bytes {
        Ok(bytes) => bytes,
        Err(error) => {
            return if too_large(&error) {
                json_error(ServerFnError::with_status(413, "the body is too large"))
            } else {
                json_error(ServerFnError::bad_request("the body cannot be read"))
            };
        }
    };
    let page_req = page_request(
        uri,
        HashMap::new(),
        query,
        headers,
        shared,
        parts.extensions,
        Form::default(),
    );
    let fut =
        AssertUnwindSafe(async move { handler(page_req, bytes.to_vec()).await }).catch_unwind();
    let done = match deadline {
        Some(deadline) => tokio::time::timeout_at(deadline, fut).await,
        None => Ok(fut.await),
    };
    match done {
        Ok(Ok(Ok(payload))) => (
            StatusCode::OK,
            [
                (CONTENT_TYPE, HeaderValue::from_static("application/json")),
                (CACHE_CONTROL, HeaderValue::from_static("no-store")),
            ],
            payload,
        )
            .into_response(),
        Ok(Ok(Err(error))) => json_error(error),
        Ok(Err(_)) => {
            eprintln!("weave: {}: the server function panicked", uri.path());
            json_error(ServerFnError::new("internal server error"))
        }
        Err(_) => {
            eprintln!(
                "weave: {}: the server function did not finish in time",
                uri.path()
            );
            json_error(ServerFnError::new(
                "the server function did not finish in time",
            ))
        }
    }
}

/// Checks a form post and reads its body, before the action runs. The error
/// is the answer to send.
pub(super) async fn accept(
    shared: &Shared,
    uri: &Uri,
    headers: &HeaderMap,
    request: Request,
    deadline: Option<Instant>,
) -> Result<(Extensions, Form), Box<Response>> {
    if !from_this_site(shared, headers, uri, "the post") {
        return Err(refuse(
            StatusCode::FORBIDDEN,
            "403: this post does not come from this site\n",
        ));
    }
    let Some(encoding) = encoding(headers) else {
        return Err(refuse(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "415: the body must be application/x-www-form-urlencoded or multipart/form-data\n",
        ));
    };
    let refuse_form = |(status, text): multipart::Refusal| {
        eprintln!(
            "weave: {}: the post is refused: {}",
            uri.path(),
            text.trim_end()
        );
        refuse(status, text)
    };
    let boundary = match encoding {
        Encoding::Urlencoded => None,
        Encoding::Multipart(value) => Some(multipart::boundary(value).map_err(refuse_form)?),
    };
    let (parts, body) = request.into_parts();
    let read = to_bytes(body, shared.body_limit);
    let bytes = match deadline {
        Some(deadline) => tokio::time::timeout_at(deadline, read).await.map_err(|_| {
            refuse(
                StatusCode::REQUEST_TIMEOUT,
                "408: the body came too slowly\n",
            )
        })?,
        None => read.await,
    };
    let bytes = bytes.map_err(|error| {
        if too_large(&error) {
            refuse(
                StatusCode::PAYLOAD_TOO_LARGE,
                "413: the body is too large\n",
            )
        } else {
            refuse(StatusCode::BAD_REQUEST, "400: the body cannot be read\n")
        }
    })?;
    let form = match boundary {
        None => {
            if too_many_fields(&bytes) {
                return Err(refuse_form((
                    StatusCode::PAYLOAD_TOO_LARGE,
                    "413: the form has too many fields\n",
                )));
            }
            Form {
                fields: form_urlencoded::parse(&bytes).into_owned().collect(),
                files: Vec::new(),
            }
        }
        // The whole body is here, so the parser never has to wait. If it
        // would, the body is not complete.
        Some(boundary) => multipart::parse(bytes, boundary, shared.file_limit, shared.part_limit)
            .now_or_never()
            .unwrap_or(Err((
                StatusCode::BAD_REQUEST,
                "400: the body is not valid multipart/form-data\n",
            )))
            .map_err(refuse_form)?,
    };
    Ok((parts.extensions, form))
}
