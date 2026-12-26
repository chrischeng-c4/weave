//! Signed cookies and sessions (ADR 0020).
//!
//! The value of a signed cookie is `v1.<expiry>.<value>.<signature>`: see
//! [`signature`] for what the signature covers.

use std::ffi::OsString;
use std::fmt;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::http::HeaderMap;
use axum::http::header::SET_COOKIE;
use base64::Engine;
use base64::engine::DecodePaddingMode;
use base64::engine::general_purpose::{GeneralPurpose, GeneralPurposeConfig, URL_SAFE_NO_PAD};
use hmac::{Hmac, KeyInit, Mac};
use serde::Serialize;
use serde::de::DeserializeOwned;
use sha2::Sha256;

use crate::cookie::{self, Cookie};

/// The fewest bytes of a key.
const KEY_BYTES: usize = 32;

/// The life of a session and of a signed cookie, at the start.
const MAX_AGE: Duration = Duration::from_secs(7 * 24 * 3600);

/// The most bytes of a `set-cookie` value that a browser surely keeps.
const LIMIT: usize = 4096;

/// The first part of each value, and of each signature input.
const FORMAT: &str = "v1";
const DOMAIN: &str = "weave-signed-v1";

/// What a signature is for, so one kind of value is not read as the other.
/// [`FRAME`] is never a cookie: it is the session in the hashes of a frame.
const SESSION: &str = "session";
const COOKIE: &str = "cookie";
const FRAME: &str = "frame";

/// The name of the session cookie, without the prefix.
const NAME: &str = "session";

/// The prefix that lets only this host set a cookie, over HTTPS.
const HOST_PREFIX: &str = "__Host-";

/// The standard alphabet of base64, with or without padding.
const KEY_BASE64: GeneralPurpose = GeneralPurpose::new(
    &base64::alphabet::STANDARD,
    GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent),
);

/// The secret key of the signatures of [`Sessions`]. It has at least 32 bytes.
///
/// Make one with `openssl rand -base64 32`, keep it out of the repository, and
/// give it to the server in an environment variable. `Debug` does not show it.
pub struct SigningKey(Vec<u8>);

impl SigningKey {
    /// A new key from the random numbers of the system. It is for tests and
    /// development: the sessions end when the server stops.
    ///
    /// # Panics
    ///
    /// When the system gives no random numbers.
    pub fn random() -> Self {
        let mut bytes = vec![0; KEY_BYTES];
        getrandom::fill(&mut bytes).expect("the system gives random numbers");
        Self(bytes)
    }

    /// A key from base64 of the standard alphabet, with or without padding.
    /// White space at the ends is ignored.
    ///
    /// # Errors
    ///
    /// When the text is not base64, or the key has fewer than 32 bytes. The
    /// error does not hold the text.
    pub fn from_base64(text: &str) -> Result<Self, KeyError> {
        Self::decode(text).map_err(|problem| KeyError {
            variable: None,
            problem,
        })
    }

    /// The key in an environment variable: see [`SigningKey::from_base64`].
    ///
    /// # Errors
    ///
    /// When the variable is not set, or its value is not a key. The error
    /// names the variable and does not hold the value.
    pub fn from_env(variable: &str) -> Result<Self, KeyError> {
        Self::from_variable(variable, std::env::var_os(variable))
    }

    fn from_variable(variable: &str, value: Option<OsString>) -> Result<Self, KeyError> {
        let key = match &value {
            None => Err(Problem::NotSet),
            Some(value) => match value.to_str() {
                Some(text) => Self::decode(text),
                None => Err(Problem::NotBase64),
            },
        };
        key.map_err(|problem| KeyError {
            variable: Some(variable.to_owned()),
            problem,
        })
    }

    fn decode(text: &str) -> Result<Self, Problem> {
        // The error of the decoder holds a byte of the key, so it is dropped.
        let bytes = KEY_BASE64
            .decode(text.trim_ascii())
            .map_err(|_| Problem::NotBase64)?;
        if bytes.len() < KEY_BYTES {
            return Err(Problem::Short);
        }
        Ok(Self(bytes))
    }
}

impl fmt::Debug for SigningKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SigningKey(..)")
    }
}

/// Why a [`SigningKey`] cannot be used. It never holds the key.
#[derive(Debug)]
pub struct KeyError {
    variable: Option<String>,
    problem: Problem,
}

#[derive(Clone, Copy, Debug)]
enum Problem {
    NotSet,
    NotBase64,
    Short,
}

impl fmt::Display for KeyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.variable {
            Some(variable) => write!(f, "the key in the variable {variable}")?,
            None => f.write_str("the key")?,
        }
        f.write_str(match self.problem {
            Problem::NotSet => " is not set",
            Problem::NotBase64 => " is not base64",
            Problem::Short => " has fewer than 32 bytes",
        })
    }
}

impl std::error::Error for KeyError {}

/// Why a session or a signed cookie cannot be made.
#[derive(Debug)]
#[non_exhaustive]
pub enum SessionError {
    /// [`crate::App::sessions`] was not called.
    NotConfigured,
    /// The `set-cookie` value is longer than 4096 bytes.
    TooLarge,
    /// The clock of the server is before 1970.
    Clock,
    /// The value cannot be written as JSON.
    Value(serde_json::Error),
    /// The name or the path of the cookie cannot be sent.
    Cookie(String),
}

impl fmt::Display for SessionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotConfigured => f.write_str("App::sessions was not called"),
            Self::TooLarge => f.write_str("the cookie is longer than 4096 bytes"),
            Self::Clock => f.write_str("the clock of the server is before 1970"),
            Self::Value(error) => write!(f, "the value cannot be written as JSON: {error}"),
            Self::Cookie(problem) => f.write_str(problem),
        }
    }
}

impl std::error::Error for SessionError {}

/// The keys and the settings of signed cookies and sessions. Give it to
/// [`crate::App::sessions`].
///
/// A clone is cheap and reads the same cookies, so a route of
/// [`crate::App::merge`] and a middleware can use one. A route of
/// [`crate::App::api`] gets it as `Extension<Sessions>`.
///
/// ```
/// use weave::{Sessions, SigningKey};
///
/// let sessions = Sessions::new(SigningKey::random());
/// let cookie = sessions.start(&"ada")?;
/// # Ok::<(), weave::SessionError>(())
/// ```
///
/// The value of a session is signed, **not encrypted**: the user can read it.
/// There is no store on the server, so a copy of the cookie works until it
/// expires, also after the user signs out.
#[derive(Clone, Debug)]
pub struct Sessions {
    key: Arc<SigningKey>,
    old: Vec<Arc<SigningKey>>,
    max_age: Duration,
    /// Without the prefix.
    name: String,
    secure: bool,
}

impl Sessions {
    /// Sessions that are signed with `key`. They live 7 days.
    pub fn new(key: SigningKey) -> Self {
        Self {
            key: Arc::new(key),
            old: Vec::new(),
            max_age: MAX_AGE,
            name: NAME.to_owned(),
            secure: true,
        }
    }

    /// Also reads cookies that were signed with another key, usually the old
    /// one. New cookies use the key of [`Sessions::new`].
    #[must_use]
    pub fn also_accept(mut self, key: SigningKey) -> Self {
        self.old.push(Arc::new(key));
        self
    }

    /// Sets the life of a session from its start, and of a signed cookie
    /// without a `max_age` of its own. Only whole seconds count.
    #[must_use]
    pub fn max_age(mut self, age: Duration) -> Self {
        self.max_age = age;
        self
    }

    /// Sets the name of the session cookie, for two apps on one host. The
    /// cookie is `__Host-<name>`.
    #[must_use]
    pub fn name(mut self, name: &str) -> Self {
        name.strip_prefix(HOST_PREFIX)
            .unwrap_or(name)
            .clone_into(&mut self.name);
        self
    }

    /// For development on plain HTTP: the session cookie has no `Secure` and
    /// no `__Host-` prefix, and signed cookies keep their own setting.
    #[must_use]
    pub fn not_secure(mut self) -> Self {
        self.secure = false;
        self
    }

    /// The session of a request with these headers: the first cookie of the
    /// name with a right signature that has not expired and whose value fits
    /// `T`. `None` when there is no such cookie.
    pub fn read<T: DeserializeOwned>(&self, headers: &HeaderMap) -> Option<T> {
        self.read_at(headers, SystemTime::now())
    }

    fn read_at<T: DeserializeOwned>(&self, headers: &HeaderMap, now: SystemTime) -> Option<T> {
        self.first_valid(headers, SESSION, &self.session_name(), now, |value| {
            serde_json::from_slice(&value).ok()
        })
    }

    /// The JSON of the session of a request with these headers.
    pub(crate) fn value(&self, headers: &HeaderMap) -> Option<Vec<u8>> {
        let name = self.session_name();
        self.first_valid(headers, SESSION, &name, SystemTime::now(), Some)
    }

    /// The session of the request as the frame of a page has it (ADR 0031):
    /// an HMAC with the current key, so that the hashes in a page cannot test a
    /// guess of the value.
    pub(crate) fn frame_value(&self, headers: &HeaderMap) -> Option<[u8; 32]> {
        Some(self.for_frame(&self.value(headers)?))
    }

    fn for_frame(&self, value: &[u8]) -> [u8; 32] {
        signature(&self.key, FRAME, &self.session_name(), "", value)
    }

    /// When the browser has another session value after a response with these
    /// headers than the request has: the new one as [`Sessions::frame_value`]
    /// has it, or that there is none then. The browser keeps the last cookie of
    /// the name.
    pub(crate) fn changed(
        &self,
        request: &HeaderMap,
        response: &HeaderMap,
    ) -> Option<Option<[u8; 32]>> {
        let name = self.session_name();
        let last = response
            .get_all(SET_COOKIE)
            .iter()
            .rev()
            .find_map(|header| {
                let mut parts = header.as_bytes().split(|byte| *byte == b';');
                let (set, token) = cookie::split(parts.next()?)?;
                (set == name.as_bytes()).then_some((token, parts))
            });
        let (token, mut attributes) = last?;
        let removed = attributes.any(|attribute| is_removal(attribute.trim_ascii()));
        let after = (!removed)
            .then(|| seconds(SystemTime::now()))
            .flatten()
            .and_then(|now| self.current(SESSION, &name, token, now));
        (after != self.value(request)).then(|| after.map(|value| self.for_frame(&value)))
    }

    /// The cookie that starts a session with this value. Send it with
    /// [`crate::PageResult::cookie`], after you checked who the user is.
    ///
    /// # Errors
    ///
    /// See [`SessionError`].
    pub fn start<T: Serialize>(&self, value: &T) -> Result<Cookie, SessionError> {
        self.start_at(value, SystemTime::now())
    }

    fn start_at<T: Serialize>(&self, value: &T, now: SystemTime) -> Result<Cookie, SessionError> {
        let value = serde_json::to_vec(value).map_err(SessionError::Value)?;
        let name = self.session_name();
        let token = self.token(SESSION, &name, &value, self.max_age, now)?;
        fits(self.plain(&name, &token).max_age(self.max_age))
    }

    /// The cookie that makes the browser delete the session. A copy of the
    /// old cookie still works until it expires.
    pub fn end(&self) -> Cookie {
        let cookie = Cookie::remove(&self.session_name());
        if self.secure {
            cookie
        } else {
            cookie.not_secure()
        }
    }

    /// The cookie with its value signed. The signature covers the name and the
    /// value, not the path or the other attributes. The cookie lives as long
    /// as its `max_age`, or [`Sessions::max_age`]. A cookie of
    /// [`Cookie::remove`] stays as it is.
    ///
    /// # Errors
    ///
    /// See [`SessionError`]. A name with `__Host-` needs `Secure` and
    /// `Path=/`, because a browser drops the cookie without them.
    pub fn sign(&self, cookie: Cookie) -> Result<Cookie, SessionError> {
        self.sign_at(cookie, SystemTime::now())
    }

    fn sign_at(&self, cookie: Cookie, now: SystemTime) -> Result<Cookie, SessionError> {
        if has_host_prefix(cookie.name()) && !cookie.fits_host_prefix() {
            return Err(SessionError::Cookie(format!(
                "the cookie `{}` must be secure and have the path `/`",
                cookie.name()
            )));
        }
        if cookie.is_removal() {
            return Ok(cookie);
        }
        let age = cookie.age().unwrap_or(self.max_age);
        let token = self.token(COOKIE, cookie.name(), cookie.value().as_bytes(), age, now)?;
        fits(cookie.with_value(token).max_age(age))
    }

    /// The value of a cookie that [`Sessions::sign`] made: the first cookie of
    /// this name with a right signature that has not expired. `None` when there
    /// is no such cookie.
    ///
    /// Another subdomain can set a cookie without the `__Host-` prefix, so it
    /// can give the user an older or another valid value of the same name.
    pub fn signed_cookie(&self, headers: &HeaderMap, name: &str) -> Option<String> {
        self.signed_cookie_at(headers, name, SystemTime::now())
    }

    fn signed_cookie_at(&self, headers: &HeaderMap, name: &str, now: SystemTime) -> Option<String> {
        self.first_valid(headers, COOKIE, name, now, |value| {
            String::from_utf8(value).ok()
        })
    }

    /// The name of the session cookie, as the browser has it.
    fn session_name(&self) -> String {
        if self.secure {
            format!("{HOST_PREFIX}{}", self.name)
        } else {
            self.name.clone()
        }
    }

    /// Whether the answer to this request can belong to one user: the request
    /// carries the session or a signed cookie, or the response sets one. Only
    /// the name and the form of a value count, not whether it is valid.
    pub(crate) fn is_private(&self, request: &HeaderMap, response: &HeaderMap) -> bool {
        let name = self.session_name();
        cookie::values(request, &name).next().is_some()
            || cookie::pairs(request).any(|(_, value)| has_signed_form(value))
            || self.sets_private(response)
    }

    /// Whether a response with these headers sets the session or a signed
    /// cookie, or removes the session.
    pub(crate) fn sets_private(&self, response: &HeaderMap) -> bool {
        let name = self.session_name();
        response.get_all(SET_COOKIE).iter().any(|header| {
            let pair = header.as_bytes().split(|byte| *byte == b';').next();
            pair.and_then(cookie::split)
                .is_some_and(|(set, value)| set == name.as_bytes() || has_signed_form(value))
        })
    }

    fn plain(&self, name: &str, value: &str) -> Cookie {
        let cookie = Cookie::new(name, value);
        if self.secure {
            cookie
        } else {
            cookie.not_secure()
        }
    }

    fn token(
        &self,
        purpose: &str,
        name: &str,
        value: &[u8],
        age: Duration,
        now: SystemTime,
    ) -> Result<String, SessionError> {
        let now = seconds(now).ok_or(SessionError::Clock)?;
        let expiry = now.saturating_add(age.as_secs()).to_string();
        let signature = signature(&self.key, purpose, name, &expiry, value);
        Ok(format!(
            "{FORMAT}.{expiry}.{}.{}",
            URL_SAFE_NO_PAD.encode(value),
            URL_SAFE_NO_PAD.encode(signature)
        ))
    }

    /// What `parse` makes of the first cookie of this name that has a right
    /// signature, has not expired and that `parse` takes. A cookie that fails
    /// does not hide a later one.
    fn first_valid<T>(
        &self,
        headers: &HeaderMap,
        purpose: &str,
        name: &str,
        now: SystemTime,
        parse: impl Fn(Vec<u8>) -> Option<T>,
    ) -> Option<T> {
        let now = seconds(now)?;
        cookie::values(headers, name)
            .find_map(|token| parse(self.current(purpose, name, token, now)?))
    }

    /// The value of a token with a right signature that has not expired.
    fn current(&self, purpose: &str, name: &str, token: &[u8], now: u64) -> Option<Vec<u8>> {
        let (expiry, value) = self.open(purpose, name, token)?;
        // The expiry is read only now: the signature is right.
        (now < expiry.parse::<u64>().ok()?).then_some(value)
    }

    /// The text of the expiry and the value of a token, when its signature is
    /// right for one of the keys.
    fn open<'a>(&self, purpose: &str, name: &str, token: &'a [u8]) -> Option<(&'a str, Vec<u8>)> {
        if token.len() > LIMIT {
            return None;
        }
        let mut parts = std::str::from_utf8(token).ok()?.split('.');
        let (format, expiry, value, mac) =
            (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
        if format != FORMAT || parts.next().is_some() {
            return None;
        }
        // The decoder is strict: each value has one text.
        let value = URL_SAFE_NO_PAD.decode(value).ok()?;
        let mac = URL_SAFE_NO_PAD.decode(mac).ok()?;
        std::iter::once(&self.key)
            .chain(&self.old)
            .any(|key| {
                // `verify_slice` takes constant time.
                signer(key, purpose, name, expiry, &value)
                    .verify_slice(&mac)
                    .is_ok()
            })
            .then_some((expiry, value))
    }
}

/// Whether a browser applies the rules of `__Host-` to this name.
fn has_host_prefix(name: &str) -> bool {
    name.as_bytes()
        .get(..HOST_PREFIX.len())
        .is_some_and(|start| start.eq_ignore_ascii_case(HOST_PREFIX.as_bytes()))
}

/// Whether a cookie value starts like a signed one: `v1.`, digits and `.`.
fn has_signed_form(value: &[u8]) -> bool {
    let Some(rest) = value
        .strip_prefix(FORMAT.as_bytes())
        .and_then(|rest| rest.strip_prefix(b"."))
    else {
        return false;
    };
    let digits = rest.iter().take_while(|byte| byte.is_ascii_digit()).count();
    digits > 0 && rest.get(digits) == Some(&b'.')
}

/// Whether an attribute of `set-cookie` makes the browser delete the cookie at
/// once.
fn is_removal(attribute: &[u8]) -> bool {
    cookie::split(attribute)
        .is_some_and(|(name, value)| name.eq_ignore_ascii_case(b"max-age") && value == b"0")
}

/// The cookie, when the browser can keep it.
fn fits(cookie: Cookie) -> Result<Cookie, SessionError> {
    let header = cookie.header().map_err(SessionError::Cookie)?;
    if header.len() > LIMIT {
        return Err(SessionError::TooLarge);
    }
    Ok(cookie)
}

fn seconds(time: SystemTime) -> Option<u64> {
    time.duration_since(UNIX_EPOCH)
        .ok()
        .map(|since| since.as_secs())
}

/// HMAC-SHA256 over five fields, each as its length in 8 bytes (big-endian)
/// and then its bytes: the version of the format, the purpose, the name of the
/// cookie, the text of the expiry and the value. So no two inputs give the same
/// bytes.
fn signer(key: &SigningKey, purpose: &str, name: &str, expiry: &str, value: &[u8]) -> Hmac<Sha256> {
    let mut mac = Hmac::<Sha256>::new_from_slice(&key.0).expect("HMAC takes a key of any length");
    for field in [
        DOMAIN.as_bytes(),
        purpose.as_bytes(),
        name.as_bytes(),
        expiry.as_bytes(),
        value,
    ] {
        mac.update(&(field.len() as u64).to_be_bytes());
        mac.update(field);
    }
    mac
}

/// The signature of one value: see [`signer`].
fn signature(key: &SigningKey, purpose: &str, name: &str, expiry: &str, value: &[u8]) -> [u8; 32] {
    signer(key, purpose, name, expiry, value)
        .finalize()
        .into_bytes()
        .into()
}

#[cfg(test)]
mod tests;
