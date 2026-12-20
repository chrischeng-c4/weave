//! Signed cookies and sessions (ADR 0020).

use std::ffi::OsString;
use std::fmt;
use std::time::{Duration, SystemTime};

use axum::http::HeaderMap;
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::cookie::Cookie;

/// The secret key of the signatures.
#[derive(Debug)]
pub struct SigningKey;

impl SigningKey {
    /// A new key.
    pub fn random() -> Self {
        Self
    }

    /// A key from base64.
    pub fn from_base64(_text: &str) -> Result<Self, KeyError> {
        Ok(Self)
    }

    /// A key from an environment variable.
    pub fn from_env(variable: &str) -> Result<Self, KeyError> {
        Self::from_variable(variable, std::env::var_os(variable))
    }

    fn from_variable(_variable: &str, _value: Option<OsString>) -> Result<Self, KeyError> {
        Ok(Self)
    }
}

/// Why a key cannot be used.
#[derive(Debug)]
pub struct KeyError;

impl fmt::Display for KeyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("stub")
    }
}

impl std::error::Error for KeyError {}

/// Why a signed cookie cannot be made.
#[derive(Debug)]
#[non_exhaustive]
pub enum SessionError {
    /// `App::sessions` was not called.
    NotConfigured,
    /// The `set-cookie` value is longer than 4096 bytes.
    TooLarge,
}

impl fmt::Display for SessionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("stub")
    }
}

impl std::error::Error for SessionError {}

/// The keys and the settings of signed cookies and sessions.
#[derive(Clone, Debug)]
pub struct Sessions;

impl Sessions {
    /// Sessions that are signed with `key`.
    pub fn new(_key: SigningKey) -> Self {
        Self
    }

    /// Also reads cookies of another key.
    pub fn also_accept(self, _key: SigningKey) -> Self {
        self
    }

    /// The life of a cookie.
    pub fn max_age(self, _age: Duration) -> Self {
        self
    }

    /// The name of the session cookie.
    pub fn name(self, _name: &str) -> Self {
        self
    }

    /// For plain HTTP.
    pub fn not_secure(self) -> Self {
        self
    }

    /// The session of a request.
    pub fn read<T: DeserializeOwned>(&self, headers: &HeaderMap) -> Option<T> {
        self.read_at(headers, SystemTime::now())
    }

    fn read_at<T: DeserializeOwned>(&self, _headers: &HeaderMap, _now: SystemTime) -> Option<T> {
        None
    }

    /// The cookie that starts a session.
    pub fn start<T: Serialize>(&self, value: &T) -> Result<Cookie, SessionError> {
        self.start_at(value, SystemTime::now())
    }

    fn start_at<T: Serialize>(&self, _value: &T, _now: SystemTime) -> Result<Cookie, SessionError> {
        Err(SessionError::NotConfigured)
    }

    /// The cookie that ends the session.
    pub fn end(&self) -> Cookie {
        Cookie::new("stub", "")
    }

    /// Signs the value of a cookie.
    pub fn sign(&self, cookie: Cookie) -> Result<Cookie, SessionError> {
        self.sign_at(cookie, SystemTime::now())
    }

    fn sign_at(&self, _cookie: Cookie, _now: SystemTime) -> Result<Cookie, SessionError> {
        Err(SessionError::NotConfigured)
    }

    /// The value of a signed cookie.
    pub fn signed_cookie(&self, headers: &HeaderMap, name: &str) -> Option<String> {
        self.signed_cookie_at(headers, name, SystemTime::now())
    }

    fn signed_cookie_at(
        &self,
        _headers: &HeaderMap,
        _name: &str,
        _now: SystemTime,
    ) -> Option<String> {
        None
    }
}

/// The HMAC of one signed value.
fn signature(
    _key: &SigningKey,
    _purpose: &str,
    _name: &str,
    _expiry: &str,
    _value: &[u8],
) -> [u8; 32] {
    [0; 32]
}

#[cfg(test)]
mod tests;
