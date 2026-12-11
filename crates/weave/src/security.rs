//! The security headers of an app.

use std::time::Duration;

use axum::http::header::{
    REFERRER_POLICY, STRICT_TRANSPORT_SECURITY, X_CONTENT_TYPE_OPTIONS, X_FRAME_OPTIONS,
};
use axum::http::{HeaderMap, HeaderValue};

/// The security headers of every response. Give it to [`crate::App::security`].
///
/// An app without a call to that function has [`Security::new`]:
///
/// - `x-content-type-options: nosniff`
/// - `referrer-policy: strict-origin-when-cross-origin`
/// - `x-frame-options: SAMEORIGIN`
///
/// A response that already has one of these headers keeps its own value, so a
/// page and a route of [`crate::App::merge`] can set another one.
///
/// ```
/// use std::time::Duration;
///
/// let security = weave::Security::new().hsts(Duration::from_secs(31_536_000));
/// ```
#[derive(Clone)]
pub struct Security {
    basics: bool,
    frames_restricted: bool,
    hsts: Option<Duration>,
}

impl Default for Security {
    fn default() -> Self {
        Self::new()
    }
}

impl Security {
    /// The headers of the list above.
    pub fn new() -> Self {
        Self {
            basics: true,
            frames_restricted: true,
            hsts: None,
        }
    }

    /// No headers at all, for example when a proxy in front of the server
    /// sets them.
    pub fn none() -> Self {
        Self {
            basics: false,
            frames_restricted: false,
            hsts: None,
        }
    }

    /// Lets other sites show the pages in a frame.
    #[must_use]
    pub fn allow_framing(mut self) -> Self {
        self.frames_restricted = false;
        self
    }

    /// Sends `strict-transport-security: max-age=<seconds>`. A browser that
    /// gets it uses only HTTPS for this host until that time passes, and you
    /// cannot take that back. Turn it on only when the site has HTTPS. The
    /// server sends it also when it gets plain HTTP from a proxy.
    #[must_use]
    pub fn hsts(mut self, max_age: Duration) -> Self {
        self.hsts = Some(max_age);
        self
    }

    /// Adds the headers that the response does not have.
    pub(crate) fn apply(&self, headers: &mut HeaderMap) {
        if self.basics {
            headers
                .entry(X_CONTENT_TYPE_OPTIONS)
                .or_insert(HeaderValue::from_static("nosniff"));
            headers
                .entry(REFERRER_POLICY)
                .or_insert(HeaderValue::from_static("strict-origin-when-cross-origin"));
        }
        if self.frames_restricted {
            headers
                .entry(X_FRAME_OPTIONS)
                .or_insert(HeaderValue::from_static("SAMEORIGIN"));
        }
        if let Some(max_age) = self.hsts
            && let Ok(value) = HeaderValue::from_str(&format!("max-age={}", max_age.as_secs()))
        {
            headers.entry(STRICT_TRANSPORT_SECURITY).or_insert(value);
        }
    }
}
