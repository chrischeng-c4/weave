//! Redirects: where a page may send the browser.

use axum::http::header::LOCATION;
use axum::http::{HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};

use crate::url;

/// The response for a redirect of a page. The error is a message for the log.
///
/// A redirect of this site takes only a path. The target often holds text of
/// the request, so a complete URL would let a link on this site send the
/// reader to another site.
pub(crate) fn response(target: &str, external: bool, permanent: bool) -> Result<Response, String> {
    let (allowed, rule) = if external {
        (url::is_web(target), "an http or https URL")
    } else {
        (
            url::is_path(target),
            "a path on this site. For another site, use `PageResult::ExternalRedirect`",
        )
    };
    let location = allowed
        .then(|| HeaderValue::try_from(url::encode(target)).ok())
        .flatten()
        .ok_or_else(|| format!("the redirect target {target:?} is not {rule}"))?;
    let status = if permanent {
        StatusCode::PERMANENT_REDIRECT
    } else {
        StatusCode::SEE_OTHER
    };
    Ok((status, [(LOCATION, location)]).into_response())
}
