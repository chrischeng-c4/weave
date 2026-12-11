//! The security headers of an app.

use std::time::Duration;

use axum::http::header::{
    CONTENT_SECURITY_POLICY, CONTENT_SECURITY_POLICY_REPORT_ONLY, REFERRER_POLICY,
    STRICT_TRANSPORT_SECURITY, X_CONTENT_TYPE_OPTIONS, X_FRAME_OPTIONS,
};
use axum::http::{HeaderMap, HeaderName, HeaderValue};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use sha2::{Digest, Sha256};

use crate::document::Document;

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
    csp: Option<Csp>,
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
            csp: None,
        }
    }

    /// No headers at all, for example when a proxy in front of the server
    /// sets them.
    pub fn none() -> Self {
        Self {
            basics: false,
            frames_restricted: false,
            hsts: None,
            csp: None,
        }
    }

    /// Lets other sites show the pages in a frame. This removes
    /// `x-frame-options` and the `frame-ancestors` of the policy.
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

    /// Sends a content security policy with each page: see [`Csp`]. It is
    /// off at the start.
    #[must_use]
    pub fn csp(mut self, csp: Csp) -> Self {
        self.csp = Some(csp);
        self
    }

    /// The policy header for one document, when the app has a policy.
    pub(crate) fn policy(&self, document: &Document) -> Option<(HeaderName, HeaderValue)> {
        let csp = self.csp.as_ref()?;
        let name = if csp.report_only {
            CONTENT_SECURITY_POLICY_REPORT_ONLY
        } else {
            CONTENT_SECURITY_POLICY
        };
        let value = csp.value(document, self.frames_restricted);
        Some((name, HeaderValue::from_str(&value).ok()?))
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

/// A content security policy that fits what weave writes. Give it to
/// [`Security::csp`].
///
/// The policy is:
///
/// ```text
/// default-src 'self'; script-src 'self'; style-src 'self';
/// style-src-attr 'unsafe-inline'; img-src 'self' data:; object-src 'none';
/// base-uri 'self'; form-action 'self'; frame-ancestors 'self'
/// ```
///
/// - Each page also gets the hash of every inline script and `<style>` that
///   its view writes. So do not build the text of a script from the data of a
///   request: the policy trusts what the view writes. Put data in a
///   `<script type="application/ld+json">` or in a `data-` attribute.
/// - A page with islands also gets `'wasm-unsafe-eval'`.
/// - A `style` attribute is allowed. An attribute such as `onclick` and a
///   `javascript:` URL are not.
/// - A form that the server sends on to another site needs that site in
///   `form-action`.
///
/// Only the pages of weave get the policy: not a static file and not a route
/// of [`crate::App::merge`]. A page that sets `content-security-policy` or
/// `content-security-policy-report-only` itself gets no policy of weave.
///
/// ```
/// let csp = weave::Csp::new()
///     .source("connect-src", "https://api.example.com")
///     .source("img-src", "https://images.example.com");
/// let security = weave::Security::new().csp(csp);
/// ```
#[derive(Clone, Default)]
pub struct Csp {
    sources: Vec<(String, String)>,
    report_only: bool,
}

impl Csp {
    /// The policy of the list above.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds one source to a directive, for example `img-src` and
    /// `https://images.example.com`. A new directive such as `connect-src`
    /// starts with the sources of the directive that it replaces, so `'self'`
    /// stays. With `'unsafe-inline'` in a directive, weave adds no hash there.
    ///
    /// A value with a space, `;`, `,` or a character outside ASCII is not
    /// added; the server writes it to the standard error stream.
    #[must_use]
    pub fn source(mut self, directive: &str, value: &str) -> Self {
        let name = !directive.is_empty()
            && directive
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte == b'-');
        let one = !value.is_empty()
            && value
                .bytes()
                .all(|byte| byte.is_ascii_graphic() && byte != b';' && byte != b',');
        if name && one {
            self.sources.push((directive.to_owned(), value.to_owned()));
        } else {
            eprintln!("weave: content security policy: {directive:?} {value:?} is not added");
        }
        self
    }

    /// Sends `content-security-policy-report-only`: the browser reports what
    /// it would block, and blocks nothing.
    #[must_use]
    pub fn report_only(mut self) -> Self {
        self.report_only = true;
        self
    }

    /// The sources that the policy of weave has for a directive.
    fn base(&self, directive: &str, frames_restricted: bool) -> Option<&'static [&'static str]> {
        Some(match directive {
            "default-src" | "script-src" | "style-src" | "base-uri" | "form-action" => &["'self'"],
            "style-src-attr" => &["'unsafe-inline'"],
            "img-src" => &["'self'", "data:"],
            "object-src" => &["'none'"],
            // A browser ignores `frame-ancestors` in a report-only policy.
            "frame-ancestors" if frames_restricted && !self.report_only => &["'self'"],
            _ => return None,
        })
    }

    /// The directive that a browser uses when a fetch directive is not there.
    fn fallback(&self, directive: &str) -> Option<&'static str> {
        let added = |name: &str| self.sources.iter().any(|(other, _)| other == name);
        Some(match directive {
            "script-src-elem" | "script-src-attr" => "script-src",
            "style-src-elem" => "style-src",
            "worker-src" if !added("child-src") => "script-src",
            "worker-src" | "frame-src" => {
                if added("child-src") {
                    "child-src"
                } else {
                    "default-src"
                }
            }
            "child-src" | "connect-src" | "font-src" | "img-src" | "manifest-src" | "media-src"
            | "prefetch-src" => "default-src",
            _ => return None,
        })
    }

    /// All sources of one directive, without the hashes.
    fn sources_of(&self, directive: &str, frames_restricted: bool) -> Vec<String> {
        let mut values: Vec<String> = match self.base(directive, frames_restricted) {
            Some(base) => base.iter().map(|value| (*value).to_owned()).collect(),
            None => self
                .fallback(directive)
                .map(|parent| self.sources_of(parent, frames_restricted))
                .unwrap_or_default(),
        };
        let added = self.sources.iter().filter(|(name, _)| name == directive);
        for (_, value) in added {
            // `'none'` next to a source has no effect, and the browser warns.
            values.retain(|other| other != "'none'");
            if !values.contains(value) {
                values.push(value.clone());
            }
        }
        values
    }

    /// The value of the header for one document.
    fn value(&self, document: &Document, frames_restricted: bool) -> String {
        let mut directives = vec![
            "default-src",
            "script-src",
            "style-src",
            "style-src-attr",
            "img-src",
            "object-src",
            "base-uri",
            "form-action",
            "frame-ancestors",
        ];
        for (name, _) in &self.sources {
            if !directives.contains(&name.as_str()) {
                directives.push(name);
            }
        }
        let scripts = hashes(&document.scripts);
        let styles = hashes(&document.styles);
        let mut policy = Vec::with_capacity(directives.len());
        for directive in directives {
            let mut values = self.sources_of(directive, frames_restricted);
            if values.is_empty() {
                continue;
            }
            let inline = values.iter().any(|value| value == "'unsafe-inline'");
            match directive {
                "script-src" | "script-src-elem" if !inline => values.extend_from_slice(&scripts),
                "style-src" | "style-src-elem" if !inline => values.extend_from_slice(&styles),
                _ => {}
            }
            if directive == "script-src" && document.wasm {
                values.push("'wasm-unsafe-eval'".to_owned());
            }
            policy.push(format!("{directive} {}", values.join(" ")));
        }
        policy.join("; ")
    }
}

/// The source expression of each inline text, without a source two times.
fn hashes(texts: &[String]) -> Vec<String> {
    let mut found = Vec::with_capacity(texts.len());
    for text in texts {
        // The HTML parser turns CRLF and CR into LF before it reads a script.
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        let hash = format!("'sha256-{}'", STANDARD.encode(Sha256::digest(text)));
        if !found.contains(&hash) {
            found.push(hash);
        }
    }
    found
}
