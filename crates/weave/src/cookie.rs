//! Cookies: reading them from a request and writing them to a response.

use std::time::Duration;

use axum::http::header::{CONTENT_TYPE, COOKIE, SET_COOKIE};
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode};
use axum::response::{IntoResponseParts, ResponseParts};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode, utf8_percent_encode};

/// The bytes that stay as they are in the value of a cookie: the unreserved
/// characters of RFC 3986. Everything else is written as `%XX`, so a value can
/// hold any text, and it can never end the cookie or start another attribute.
const VALUE: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

/// The `SameSite` attribute of a cookie.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SameSite {
    /// The browser sends the cookie only with requests that start on this
    /// site.
    Strict,
    /// The browser also sends it when a user follows a link to this site.
    /// This is the default of [`Cookie::new`].
    Lax,
    /// The browser sends it with every request, also from other sites. A
    /// cookie with this value must be secure.
    None,
}

/// A cookie to send with [`crate::PageResult::cookie`], or as a part of the
/// answer of an axum handler: `(cookie, StatusCode::NO_CONTENT)`.
///
/// The defaults are the safe ones: `Path=/; HttpOnly; Secure; SameSite=Lax`.
///
/// ```
/// use std::time::Duration;
/// use weave::{Cookie, SameSite};
///
/// let cookie = Cookie::new("theme", "dark")
///     .max_age(Duration::from_secs(3600))
///     .same_site(SameSite::Strict);
/// ```
///
/// The value can be any text: weave writes it with `%XX` and the page reads it
/// back with [`crate::PageRequest::cookie`]. The name must be a token of
/// HTTP: letters, digits and `!#$%&'*+-.^_`|~`.
///
/// A browser keeps a `Secure` cookie only on an HTTPS page. Chrome and Firefox
/// make an exception for `localhost`. For development on another address, such
/// as a LAN address, use [`Cookie::not_secure`].
#[derive(Clone, Debug)]
pub struct Cookie {
    name: String,
    value: String,
    path: String,
    max_age: Option<Duration>,
    same_site: SameSite,
    http_only: bool,
    secure: bool,
    removed: bool,
}

impl Cookie {
    /// A cookie for the whole site, until the browser closes.
    pub fn new(name: &str, value: &str) -> Self {
        Self {
            name: name.to_owned(),
            value: value.to_owned(),
            path: "/".to_owned(),
            max_age: None,
            same_site: SameSite::Lax,
            http_only: true,
            secure: true,
            removed: false,
        }
    }

    /// A cookie that makes the browser delete the cookie of this name. If the
    /// cookie was set with another path or with [`Cookie::not_secure`], call
    /// [`Cookie::path`] or [`Cookie::not_secure`] here too.
    pub fn remove(name: &str) -> Self {
        Self {
            removed: true,
            max_age: Some(Duration::ZERO),
            ..Self::new(name, "")
        }
    }

    /// How long the browser keeps the cookie.
    #[must_use]
    pub fn max_age(mut self, age: Duration) -> Self {
        self.max_age = Some(age);
        self
    }

    /// The path that the cookie is for. It starts with `/`, and it has no `;`,
    /// no control character and no character that is not ASCII.
    #[must_use]
    pub fn path(mut self, path: &str) -> Self {
        path.clone_into(&mut self.path);
        self
    }

    /// Sets `SameSite`. With [`SameSite::None`] the cookie must be secure.
    #[must_use]
    pub fn same_site(mut self, same_site: SameSite) -> Self {
        self.same_site = same_site;
        self
    }

    /// Lets scripts of the page read the cookie. Without this call the cookie
    /// is `HttpOnly`.
    #[must_use]
    pub fn script_readable(mut self) -> Self {
        self.http_only = false;
        self
    }

    /// Lets the browser send the cookie over plain HTTP. Use it only for
    /// development.
    #[must_use]
    pub fn not_secure(mut self) -> Self {
        self.secure = false;
        self
    }

    pub(crate) fn name(&self) -> &str {
        &self.name
    }

    pub(crate) fn value(&self) -> &str {
        &self.value
    }

    pub(crate) fn age(&self) -> Option<Duration> {
        self.max_age
    }

    /// Whether a browser keeps it under a name with `__Host-`.
    pub(crate) fn fits_host_prefix(&self) -> bool {
        self.secure && self.path == "/"
    }

    pub(crate) fn is_removal(&self) -> bool {
        self.removed
    }

    pub(crate) fn with_value(mut self, value: String) -> Self {
        self.value = value;
        self
    }

    /// The value of the `set-cookie` header, or why the cookie is not valid.
    pub(crate) fn header(&self) -> Result<String, String> {
        if self.name.is_empty() || !self.name.bytes().all(is_token_byte) {
            return Err(format!(
                "the cookie name `{}` is not a valid token",
                self.name
            ));
        }
        let path_ok = self.path.starts_with('/')
            && self
                .path
                .bytes()
                .all(|byte| byte.is_ascii() && !byte.is_ascii_control() && byte != b';');
        if !path_ok {
            return Err(format!(
                "the path `{}` of the cookie `{}` is not valid",
                self.path, self.name
            ));
        }
        if self.same_site == SameSite::None && !self.secure {
            return Err(format!(
                "the cookie `{}` has `SameSite=None`, so it must be secure",
                self.name
            ));
        }
        let mut text = format!(
            "{}={}; Path={}",
            self.name,
            utf8_percent_encode(&self.value, VALUE),
            self.path
        );
        if let Some(age) = self.max_age {
            text.push_str(&format!("; Max-Age={}", age.as_secs()));
        }
        if self.removed {
            text.push_str("; Expires=Thu, 01 Jan 1970 00:00:00 GMT");
        }
        if self.http_only {
            text.push_str("; HttpOnly");
        }
        if self.secure {
            text.push_str("; Secure");
        }
        text.push_str(match self.same_site {
            SameSite::Strict => "; SameSite=Strict",
            SameSite::Lax => "; SameSite=Lax",
            SameSite::None => "; SameSite=None",
        });
        Ok(text)
    }
}

/// Adds `set-cookie` to the answer of an axum handler, for example of
/// [`crate::App::api`]. A cookie that cannot be sent gives status 500, and the
/// reason goes to the standard error stream.
impl IntoResponseParts for Cookie {
    type Error = (StatusCode, [(HeaderName, &'static str); 1], &'static str);

    fn into_response_parts(self, mut parts: ResponseParts) -> Result<ResponseParts, Self::Error> {
        let value = self.header().and_then(|text| {
            HeaderValue::from_str(&text)
                .map_err(|error| format!("the cookie cannot be sent: {error}"))
        });
        match value {
            Ok(value) => {
                parts.headers_mut().append(SET_COOKIE, value);
                Ok(parts)
            }
            Err(reason) => {
                eprintln!("weave: {reason}");
                Err((
                    StatusCode::INTERNAL_SERVER_ERROR,
                    [(CONTENT_TYPE, "application/json")],
                    r#"{"status":500,"message":"internal server error"}"#,
                ))
            }
        }
    }
}

/// A byte that HTTP allows in a token.
fn is_token_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&byte)
}

/// The names and the values of the cookies in the `cookie` headers of a
/// request, in their order, as they were sent. The parse works on bytes, so a
/// cookie that is not text does not hide the others.
pub(crate) fn pairs(headers: &HeaderMap) -> impl Iterator<Item = (&[u8], &[u8])> {
    headers
        .get_all(COOKIE)
        .into_iter()
        .flat_map(|header| header.as_bytes().split(|byte| *byte == b';'))
        .filter_map(|pair| split(pair.trim_ascii()))
}

/// The name and the value of a `name=value` pair.
pub(crate) fn split(pair: &[u8]) -> Option<(&[u8], &[u8])> {
    let equals = pair.iter().position(|byte| *byte == b'=')?;
    Some((&pair[..equals], &pair[equals + 1..]))
}

/// The values of the cookies of this name: see [`pairs`].
pub(crate) fn values<'a>(headers: &'a HeaderMap, name: &'a str) -> impl Iterator<Item = &'a [u8]> {
    pairs(headers)
        .filter(move |(found, _)| *found == name.as_bytes())
        .map(|(_, value)| value)
}

/// The first cookie of this name, without quotes and decoded from `%XX`.
pub(crate) fn read(headers: &HeaderMap, name: &str) -> Option<String> {
    let mut value = values(headers, name).next()?;
    if let [b'"', inner @ .., b'"'] = value {
        value = inner;
    }
    Some(percent_decode(value).decode_utf8_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use axum::http::HeaderValue;

    use super::*;

    #[test]
    fn the_defaults_are_the_safe_ones() {
        let header = Cookie::new("a", "b").header();
        assert_eq!(
            header.as_deref(),
            Ok("a=b; Path=/; HttpOnly; Secure; SameSite=Lax")
        );
    }

    #[test]
    fn a_value_cannot_end_the_cookie() {
        let header = Cookie::new("a", "x; Path=/evil, y%").header().unwrap();
        assert!(header.starts_with("a=x%3B%20Path%3D%2Fevil%2C%20y%25; Path=/;"));
    }

    #[test]
    fn a_name_or_a_path_that_is_not_valid_is_refused() {
        assert!(Cookie::new("a b", "x").header().is_err());
        assert!(Cookie::new("", "x").header().is_err());
        assert!(Cookie::new("a", "x").path("/a;b").header().is_err());
        assert!(Cookie::new("a", "x").path("a").header().is_err());
        assert!(Cookie::new("a", "x").path("/é").header().is_err());
        let none = Cookie::new("a", "x").same_site(SameSite::None);
        assert!(none.clone().not_secure().header().is_err());
        assert!(none.header().is_ok());
    }

    #[test]
    fn remove_expires_the_cookie_with_the_same_path() {
        let header = Cookie::remove("a")
            .path("/x")
            .not_secure()
            .header()
            .unwrap();
        assert_eq!(
            header,
            "a=; Path=/x; Max-Age=0; Expires=Thu, 01 Jan 1970 00:00:00 GMT; HttpOnly; SameSite=Lax"
        );
    }

    #[test]
    fn reading_takes_the_first_value_and_decodes_it() {
        let mut headers = HeaderMap::new();
        headers.append(COOKIE, HeaderValue::from_static("a=1; b=x%20y"));
        headers.append(COOKIE, HeaderValue::from_static("b=2; c=\"q\""));
        assert_eq!(read(&headers, "b").as_deref(), Some("x y"));
        assert_eq!(read(&headers, "c").as_deref(), Some("q"));
        assert_eq!(read(&headers, "d"), None);
        assert_eq!(read(&headers, "a=1"), None);
    }
}
