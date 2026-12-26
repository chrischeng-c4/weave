//! The security headers of an app.

use std::time::Duration;

use axum::http::header::{
    CONTENT_SECURITY_POLICY, CONTENT_SECURITY_POLICY_REPORT_ONLY, REFERRER_POLICY,
    STRICT_TRANSPORT_SECURITY, X_CONTENT_TYPE_OPTIONS, X_FRAME_OPTIONS,
};
use axum::http::header::{HOST, ORIGIN};
use axum::http::{HeaderMap, HeaderName, HeaderValue, Uri};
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
/// page and a route of [`crate::App::api`] or [`crate::App::merge`] can set another one.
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
    trusted: Vec<String>,
    origin_check: bool,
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
            trusted: Vec::new(),
            origin_check: true,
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
            trusted: Vec::new(),
            origin_check: true,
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

    /// Trusts a site to send form posts to this app, for example
    /// `https://www.example.com`. The origin of [`crate::Site`] is trusted
    /// already. Add the origin that the browser shows when a proxy in front
    /// of the server changes the `host` header. A value that is not an origin
    /// is not added; the server writes it to the standard error stream.
    #[must_use]
    pub fn trust_origin(mut self, origin: &str) -> Self {
        match normalize_origin(origin) {
            Some(origin) => self.trusted.push(origin),
            None => eprintln!("weave: security: {origin:?} is not an origin, so it is not trusted"),
        }
        self
    }

    /// Turns off the check of the origin of a form post. Turn it off only when
    /// something else in front of the app does the same check.
    /// [`Security::none`] does not turn it off.
    ///
    /// The check works so. The action of a route file gets it before the
    /// server reads the body, and so does a route of [`crate::App::api`], for
    /// each method but GET, HEAD and OPTIONS. The routes of
    /// [`crate::App::merge`] do not get it. The rules, in this order:
    ///
    /// 1. The request has `origin`: it must not be `null`. It passes when it
    ///    is the origin of [`crate::Site`] or one of [`Security::trust_origin`].
    ///    Otherwise `sec-fetch-site` decides when there is one: `same-origin`
    ///    passes, and the rest does not. Without `sec-fetch-site`, the host of
    ///    the origin must be the `host` of the request.
    /// 2. No `origin`, but `sec-fetch-site`: only `same-origin` and `none`
    ///    pass.
    /// 3. Neither header: a client that is not a browser. It passes.
    /// 4. A header that is not text does not pass.
    ///
    /// A refused post gets status 403.
    #[must_use]
    pub fn no_origin_check(mut self) -> Self {
        self.origin_check = false;
        self
    }

    /// Checks that a form post comes from this site, so that another site
    /// cannot make a browser post to it with the cookies of the user. `Err`
    /// has the reason for the log. The rules are in
    /// [`Security::no_origin_check`].
    pub(crate) fn check_origin(
        &self,
        headers: &HeaderMap,
        uri: &Uri,
        site: Option<&str>,
    ) -> Result<(), String> {
        if !self.origin_check {
            return Ok(());
        }
        let fetch = match headers.get("sec-fetch-site") {
            None => None,
            Some(value) => Some(
                value
                    .to_str()
                    .map_err(|_| "the header sec-fetch-site is not text".to_owned())?,
            ),
        };
        let Some(origin) = headers.get(ORIGIN) else {
            return match fetch {
                None | Some("same-origin" | "none") => Ok(()),
                Some(other) => Err(format!("sec-fetch-site is {other}")),
            };
        };
        let origin = origin
            .to_str()
            .map_err(|_| "the header origin is not text".to_owned())?;
        let normal = normalize_origin(origin)
            .ok_or_else(|| format!("the origin {origin:?} is not an origin"))?;
        let trusted = site.and_then(normalize_origin);
        if trusted
            .iter()
            .chain(&self.trusted)
            .any(|one| *one == normal)
        {
            return Ok(());
        }
        match fetch {
            Some("same-origin") => Ok(()),
            Some(other) => Err(format!(
                "the origin {origin} is not trusted, and sec-fetch-site is {other}"
            )),
            None => {
                let host = match headers.get(HOST) {
                    Some(host) => host
                        .to_str()
                        .map_err(|_| "the header host is not text".to_owned())?
                        .to_ascii_lowercase(),
                    None => uri
                        .authority()
                        .map_or_else(String::new, |a| a.as_str().to_ascii_lowercase()),
                };
                let scheme = if normal.starts_with("https://") {
                    "https"
                } else {
                    "http"
                };
                let host = strip_default_port(&host, scheme);
                let same = normal.split_once("://").is_some_and(|(_, own)| own == host);
                if same {
                    Ok(())
                } else {
                    Err(format!("the origin {origin} is not the host {host}"))
                }
            }
        }
    }

    /// Whether the policy of the app blocks `style` attributes.
    pub(crate) fn strict_style_attributes(&self) -> bool {
        self.csp
            .as_ref()
            .is_some_and(|csp| csp.strict_style_attributes)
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

    /// What the policy of the app does with an inline text of this directive,
    /// when weave put no hash of it there.
    pub(crate) fn inline(&self, directive: &str, text: &str) -> Inline {
        let Some(csp) = self.csp.as_ref().filter(|csp| !csp.report_only) else {
            return Inline::Allowed;
        };
        let sources = csp.sources_of(directive, self.frames_restricted);
        let has = |start: &str| sources.iter().any(|value| value.starts_with(start));
        if hashes(&[text.to_owned()])
            .iter()
            .any(|hash| sources.contains(hash))
        {
            Inline::Allowed
        } else if has("'nonce-") || has("'sha384-") || has("'sha512-") || has("'strict-dynamic'") {
            Inline::Unsure
        // A browser ignores `'unsafe-inline'` next to a hash.
        } else if has("'unsafe-inline'") && !has("'sha256-") {
            Inline::Allowed
        } else {
            Inline::Blocked
        }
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

/// What a policy does with an inline text. A later value is worse.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Inline {
    Allowed,
    Unsure,
    Blocked,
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
/// - A page with islands also gets `'wasm-unsafe-eval'`. So does a page with an
///   enhanced form in an app with islands, because the answer can have one.
/// - A `style` attribute is allowed, unless you call
///   [`Csp::strict_style_attributes`]. An attribute such as `onclick` and a
///   `javascript:` URL are not.
/// - A form that the server sends on to another site needs that site in
///   `form-action`.
///
/// Only the pages of weave get the policy: not a static file and not a route
/// of [`crate::App::api`] or [`crate::App::merge`]. A page that sets `content-security-policy` or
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
    strict_style_attributes: bool,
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

    /// Sends `style-src-attr 'none'`, so a `style` attribute has no effect.
    /// It is off at the start.
    ///
    /// - `<weave-island>` then has no `style` attribute. A page with an island,
    ///   with an enhanced form that can bring one, or, in an app with islands,
    ///   with `<main data-weave-shell>`, gets
    ///   `<style>weave-island{display:contents}</style>`, and `style-src` gets
    ///   its hash.
    /// - Your views must not use a `style` attribute, also not in an island:
    ///   the browser blocks it in the HTML and in `set_attribute`. Use a
    ///   class. `element.style` (CSSOM) is not blocked.
    /// - A second policy, for example of a proxy, also applies. It must allow
    ///   the page too.
    /// - A page that sets its own policy keeps the same HTML. Its `style-src`
    ///   must not block the rule: add
    ///   `'sha256-HRUlEah+WO24tCq6flniPOhslQ9xIYMWX2jPA0ZVOtI='`.
    /// - [`Csp::source`] with `style-src-attr` replaces `'none'`. For example,
    ///   `'unsafe-inline'` allows `style` attributes again, and the island
    ///   still has none.
    ///
    /// ```
    /// let csp = weave::Csp::new().strict_style_attributes();
    /// ```
    #[must_use]
    pub fn strict_style_attributes(mut self) -> Self {
        self.strict_style_attributes = true;
        self
    }

    /// The sources that the policy of weave has for a directive.
    fn base(&self, directive: &str, frames_restricted: bool) -> Option<&'static [&'static str]> {
        Some(match directive {
            "default-src" | "script-src" | "style-src" | "base-uri" | "form-action" => &["'self'"],
            "style-src-attr" if self.strict_style_attributes => &["'none'"],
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

/// `scheme://host[:port]` in lower case, without the default port. `None` for
/// `null` and for text that is not the origin of a website.
fn normalize_origin(origin: &str) -> Option<String> {
    let origin = origin
        .trim()
        .strip_suffix('/')
        .unwrap_or_else(|| origin.trim());
    let lower = origin.to_ascii_lowercase();
    let (scheme, rest) = lower.split_once("://")?;
    if !matches!(scheme, "http" | "https") {
        return None;
    }
    let ok = !rest.is_empty()
        && !rest.starts_with(':')
        && rest
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-._:[]".contains(c));
    ok.then(|| format!("{scheme}://{}", strip_default_port(rest, scheme)))
}

/// `example.com:443` is `example.com` for `https`.
fn strip_default_port<'a>(authority: &'a str, scheme: &str) -> &'a str {
    let default = if scheme == "https" { ":443" } else { ":80" };
    authority.strip_suffix(default).unwrap_or(authority)
}

#[cfg(test)]
mod tests {
    use axum::http::{HeaderMap, HeaderName, HeaderValue, Uri};

    use super::{Security, normalize_origin};

    fn check(security: &Security, headers: &[(&str, &[u8])], site: Option<&str>) -> bool {
        let mut map = HeaderMap::new();
        for (name, value) in headers {
            map.append(
                HeaderName::from_bytes(name.as_bytes()).unwrap(),
                HeaderValue::from_bytes(value).unwrap(),
            );
        }
        let uri: Uri = "/".parse().unwrap();
        security.check_origin(&map, &uri, site).is_ok()
    }

    #[test]
    fn the_origin_check_follows_its_rules() {
        let plain = Security::new();
        let host = ("host", &b"example.com"[..]);
        // 1: an origin.
        assert!(check(
            &plain,
            &[("origin", b"https://example.com"), host],
            None
        ));
        assert!(check(
            &plain,
            &[("origin", b"http://example.com"), host],
            None
        ));
        assert!(!check(
            &plain,
            &[("origin", b"https://evil.example"), host],
            None
        ));
        assert!(!check(&plain, &[("origin", b"null"), host], None));
        assert!(!check(&plain, &[("origin", b"not an origin"), host], None));
        assert!(!check(&plain, &[("origin", &[0xff, 0xfe]), host], None));
        // The host with a port is not the host without it.
        assert!(!check(
            &plain,
            &[("origin", b"https://example.com:8443"), host],
            None
        ));
        // `sec-fetch-site` decides when the origin is not trusted.
        let cross = [
            ("origin", &b"https://evil.example"[..]),
            ("sec-fetch-site", b"cross-site"),
            host,
        ];
        assert!(!check(&plain, &cross, None));
        let same_site = [
            ("origin", &b"http://localhost:3112"[..]),
            ("sec-fetch-site", b"same-site"),
            ("host", b"localhost:3111"),
        ];
        assert!(!check(&plain, &same_site, None));
        let same = [
            ("origin", &b"https://example.com"[..]),
            ("sec-fetch-site", b"same-origin"),
            host,
        ];
        assert!(check(&plain, &same, None));
        // The site and the trusted origins pass, in any case and with the default port.
        let origin = ("origin", &b"https://Www.Example.com:443"[..]);
        assert!(!check(&plain, &[origin, host], None));
        assert!(check(
            &plain,
            &[origin, host],
            Some("https://www.example.com")
        ));
        let trusted = Security::new().trust_origin("https://WWW.example.com");
        assert!(check(&trusted, &[origin, host], None));
        assert!(!check(
            &Security::new().trust_origin("null"),
            &[origin, host],
            None
        ));
        // 2: no origin.
        assert!(check(&plain, &[("sec-fetch-site", b"same-origin")], None));
        assert!(check(&plain, &[("sec-fetch-site", b"none")], None));
        assert!(!check(&plain, &[("sec-fetch-site", b"same-site")], None));
        assert!(!check(&plain, &[("sec-fetch-site", b"cross-site")], None));
        assert!(!check(&plain, &[("sec-fetch-site", &[0xff])], None));
        // 3: a client that is not a browser.
        assert!(check(&plain, &[], None));
        // The check is on with `Security::none`, and off with `no_origin_check`.
        assert!(!check(&Security::none(), &cross, None));
        assert!(check(&Security::new().no_origin_check(), &cross, None));
    }

    #[test]
    fn the_host_can_come_from_the_uri() {
        let uri: Uri = "https://example.com/".parse().unwrap();
        let mut headers = HeaderMap::new();
        headers.insert("origin", HeaderValue::from_static("https://example.com"));
        assert!(Security::new().check_origin(&headers, &uri, None).is_ok());
    }

    #[test]
    fn origins_are_normalized() {
        assert_eq!(
            normalize_origin("https://Example.com:443").as_deref(),
            Some("https://example.com")
        );
        assert_eq!(
            normalize_origin("http://example.com:80/").as_deref(),
            Some("http://example.com")
        );
        assert_eq!(
            normalize_origin("http://localhost:3000").as_deref(),
            Some("http://localhost:3000")
        );
        assert_eq!(normalize_origin("null"), None);
        assert_eq!(normalize_origin("https://example.com/path"), None);
        assert_eq!(normalize_origin("ftp://example.com"), None);
        assert_eq!(normalize_origin("https://"), None);
    }
}
