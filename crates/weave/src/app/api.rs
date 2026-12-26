//! The rules around the routes of `App::api` (ADR 0037, section A).

use super::request::{from_this_site, json_error};
use super::{Shared, deadline, drain};
use crate::server_fn::ServerFnError;
use axum::Router;
use axum::extract::{DefaultBodyLimit, Request};
use axum::http::header::{CACHE_CONTROL, CONTENT_ENCODING, CONTENT_LENGTH, CONTENT_TYPE};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode};
use axum::middleware::{Next, from_fn};
use axum::response::Response;
use futures_util::FutureExt;
use std::panic::AssertUnwindSafe;
use std::sync::Arc;

/// Puts the rules around each route. A path that is not in the router comes to
/// the fallback of the app: see [`unknown_path`].
pub(super) fn wrap(router: Router, shared: &Arc<Shared>) -> Router {
    let shared = Arc::clone(shared);
    router
        .method_not_allowed_fallback(|| async {
            json_error(ServerFnError::with_status(
                405,
                "this path does not have this method",
            ))
        })
        // It is around the answer 405 and the fallback of a path too.
        .layer(from_fn(move |request: Request, next: Next| {
            let shared = Arc::clone(&shared);
            async move { respond(&shared, request, next).await }
        }))
}

/// The answer for a path below `/api/` that nothing serves. `None` for
/// another path.
pub(super) fn unknown_path(path: &str) -> Option<Response> {
    path.starts_with("/api/")
        .then(|| json_error(ServerFnError::not_found("there is nothing at this path")))
}

async fn respond(shared: &Shared, mut request: Request, next: Next) -> Response {
    let deadline = deadline(shared.timeout);
    let reads = [Method::GET, Method::HEAD, Method::OPTIONS].contains(request.method());
    if !reads && !from_this_site(shared, request.headers(), request.uri(), "the request") {
        return json_error(ServerFnError::forbidden(
            "this request does not come from this site",
        ));
    }
    // A value that the request has already is about this request, so it stays.
    let mut extensions = (*shared.state).clone();
    if let Some(sessions) = &shared.sessions {
        extensions.insert(sessions.clone());
    }
    extensions.extend(std::mem::take(request.extensions_mut()));
    *request.extensions_mut() = extensions;
    DefaultBodyLimit::max(shared.body_limit).apply(&mut request);
    let version = request.version();
    let (parts, body) = request.into_parts();
    let (body, loan) = drain::lend(&parts, body);
    let request = Request::from_parts(parts, body);

    let path = request.uri().path().to_owned();
    // The call itself can panic too, so it is inside the future.
    let answer = AssertUnwindSafe(async move { next.run(request).await }).catch_unwind();
    let done = match deadline {
        Some(deadline) => tokio::time::timeout_at(deadline, answer).await,
        None => Ok(answer.await),
    };
    match done {
        Ok(Ok(response)) => {
            let mut response = finish(response);
            // It is after the time limit of the handler, so that a body that
            // is still on its way does not turn the 413 into a 500.
            if response.status() == StatusCode::PAYLOAD_TOO_LARGE {
                let ended = match loan {
                    Some(loan) => loan.rest(shared.body_limit, deadline).await,
                    None => true,
                };
                drain::close_unless(ended, version, &mut response);
            }
            response
        }
        Ok(Err(_)) => {
            eprintln!("weave: {path}: the handler panicked");
            json_error(ServerFnError::new("internal server error"))
        }
        Err(_) => {
            eprintln!("weave: {path}: the handler did not finish in time");
            json_error(ServerFnError::new("the handler did not finish in time"))
        }
    }
}

/// The answer of a handler, with the last rules.
fn finish(mut response: Response) -> Response {
    // An extractor says "too large" as a text.
    if response.status() == StatusCode::PAYLOAD_TOO_LARGE && is_text(response.headers()) {
        let (own, body) =
            json_error(ServerFnError::with_status(413, "the body is too large")).into_parts();
        for name in [CONTENT_LENGTH, CONTENT_ENCODING] {
            response.headers_mut().remove(name);
        }
        response.headers_mut().extend(own.headers);
        *response.body_mut() = body;
    }
    response
        .headers_mut()
        .entry(CACHE_CONTROL)
        .or_insert(HeaderValue::from_static("no-store"));
    response
}

fn is_text(headers: &HeaderMap) -> bool {
    headers
        .get(CONTENT_TYPE)
        .is_some_and(|kind| kind.as_bytes().starts_with(b"text/plain"))
}
