//! Redirects: where a page may send the browser.

use axum::http::header::LOCATION;
use axum::http::{HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};

use crate::base_path;
use crate::url;

/// The status of a redirect.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    /// 303: the reader goes to the target with a `GET`.
    See,
    /// 308: the target has replaced the page for good.
    Permanent,
    /// 302, for a tracking link: no cache keeps it.
    Found,
}

/// The response for a redirect of a page. The error is a message for the log.
///
/// A redirect of this site takes only a path. The target often holds text of
/// the request, so a complete URL would let a link on this site send the
/// reader to another site. When `base_path` is non-empty, site-internal
/// redirects are prefixed with it.
pub(crate) fn response(
    target: &str,
    external: bool,
    kind: Kind,
    prefix: &str,
) -> Result<Response, String> {
    let (allowed, rule) = if external {
        (url::is_web(target), "an http or https URL")
    } else {
        (
            url::is_path(target),
            "a path on this site. For another site, use `PageResult::ExternalRedirect`",
        )
    };
    let resolved = if external {
        target.to_owned()
    } else {
        base_path::join(prefix, target)
    };
    let location = allowed
        .then(|| HeaderValue::try_from(url::encode(&resolved)).ok())
        .flatten()
        .ok_or_else(|| format!("the redirect target {target:?} is not {rule}"))?;
    let status = match kind {
        Kind::See => StatusCode::SEE_OTHER,
        Kind::Permanent => StatusCode::PERMANENT_REDIRECT,
        Kind::Found => StatusCode::FOUND,
    };
    Ok((status, [(LOCATION, location)]).into_response())
}
