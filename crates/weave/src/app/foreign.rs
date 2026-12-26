//! A form of another app on the same origin (ADR 0011, decision 17).
//!
//! Two apps can be on one origin, each with its own base path. For the form
//! script of an app at the root, a path of the inner app looks like one of its
//! own. So the inner app refuses such a post before anything of it runs, and the
//! script sends the form again as the browser does.

use super::{Shared, deadline, drain};
use crate::site::Site;
use axum::Router;
use axum::extract::Request;
use axum::http::header::{CONTENT_LANGUAGE, REFERER};
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, Uri};
use axum::middleware::{Next, from_fn};
use axum::response::{IntoResponse, Response};
use percent_encoding::percent_decode_str;
use std::sync::Arc;

/// The `content-language` of a post whose sender understands a refusal.
const MARK: &str = "x-weave";

/// The header of a refusal. An action that answers 412 does not have it, so the
/// script never sends a post again that an action got.
const REFUSED: HeaderName = HeaderName::from_static("weave-refused");

/// Puts the refusal around the routes and the middleware of the app. An app
/// without a base path has nothing that is outside of it.
pub(super) fn wrap(router: Router, shared: &Arc<Shared>) -> Router {
    if shared.base_path.is_empty() {
        return router;
    }
    let shared = Arc::clone(shared);
    router.layer(from_fn(move |request: Request, next: Next| {
        let shared = Arc::clone(&shared);
        async move {
            if is_foreign(&shared, &request) {
                refuse(&shared, request).await
            } else {
                next.run(request).await
            }
        }
    }))
}

/// Whether the script of another app on this origin sent the post. A post that
/// the check of the origin does not let through is not one: its route answers.
fn is_foreign(shared: &Shared, request: &Request) -> bool {
    let headers = request.headers();
    let site = shared.site.as_ref().map(Site::origin);
    request.method() == Method::POST
        && headers
            .get(CONTENT_LANGUAGE)
            .is_some_and(|value| value == MARK)
        && sent_from_outside(headers, &shared.base_path)
        && shared
            .security
            .check_origin(headers, request.uri(), site)
            .is_ok()
}

/// Whether the `referer` is a page outside of the base path. Without a page in
/// it, nobody knows, and the post is taken.
fn sent_from_outside(headers: &HeaderMap, base_path: &str) -> bool {
    let page = headers
        .get(REFERER)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<Uri>().ok())
        .filter(|page| page.scheme().is_some());
    let Some(page) = page else {
        return false;
    };
    let path = percent_decode_str(page.path()).collect::<Vec<u8>>();
    let base = percent_decode_str(base_path).collect::<Vec<u8>>();
    !path
        .strip_prefix(base.as_slice())
        .is_some_and(|rest| rest.is_empty() || rest[0] == b'/')
}

/// The same answer for each path. The body is read first, so that Firefox gets
/// the answer (ADR 0038).
async fn refuse(shared: &Shared, request: Request) -> Response {
    let (parts, body) = request.into_parts();
    let ended = drain::discard(&parts, body, shared.body_limit, deadline(shared.timeout)).await;
    let mut response = (
        StatusCode::PRECONDITION_FAILED,
        [(REFUSED, HeaderValue::from_static("1"))],
        "412: this post comes from the page of another app\n",
    )
        .into_response();
    drain::close_unless(ended, parts.version, &mut response);
    response
}
