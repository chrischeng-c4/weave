//! `App::body_limit` is one for the whole app. `/upload` needs a large one, so
//! this holds each other path to a small one.

use axum::Router;
use axum::body::Body;
use axum::extract::Request;
use axum::http::StatusCode;
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use http_body::Body as _;
use http_body_util::Limited;

/// The limit of `/upload`: a photo of a phone.
pub const UPLOAD: usize = 20 * 1024 * 1024;

/// The limit of each other path, as the one of Weave.
const OTHER: usize = 1024 * 1024;

async fn limit(request: Request, next: Next) -> Response {
    if request.uri().path() == "/upload" {
        return next.run(request).await;
    }
    // The declared length says it before a byte is read. The rest of the body
    // is not read, so a browser that still sends can show a lost connection in
    // place of the 413. No form of the app sends that much to these paths.
    if request.body().size_hint().lower() > OTHER as u64 {
        return StatusCode::PAYLOAD_TOO_LARGE.into_response();
    }
    // A body without a length is cut at the limit.
    next.run(request.map(|body| Body::new(Limited::new(body, OTHER))))
        .await
}

/// The wrapper for `App::middleware`.
pub fn wrap(router: Router) -> Router {
    router.layer(middleware::from_fn(limit))
}
