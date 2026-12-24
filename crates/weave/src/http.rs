//! Requests to an API over HTTP, for the async functions of a
//! [`load`](crate::load) and a [`write`](crate::write()).
//!
//! ```
//! use serde::{Deserialize, Serialize};
//! use weave::Cancel;
//! use weave::http::{HttpError, Request};
//!
//! #[derive(Serialize)]
//! struct Decision { approve: bool }
//! #[derive(Deserialize)]
//! struct Task { title: String }
//!
//! async fn decide(token: String, cancel: Cancel) -> Result<Task, HttpError> {
//!     Request::post("/api/v1/tasks/7/decide")
//!         .header("authorization", &format!("Bearer {token}"))
//!         .json(&Decision { approve: true })
//!         .send(&cancel)
//!         .await?
//!         .json()
//! }
//! ```
//!
//! Weave does no authentication and never sends a request twice. The design is
//! in [ADR 0028](https://github.com/chrischeng-c4/weave/blob/main/docs/adr/0028-loading-and-timers.md),
//! and for files in [ADR 0030](https://github.com/chrischeng-c4/weave/blob/main/docs/adr/0030-files-over-http.md).

#[cfg(any(test, target_arch = "wasm32"))]
mod date;
#[cfg(target_arch = "wasm32")]
pub(crate) mod fetch;
mod multipart;
#[cfg(target_arch = "wasm32")]
mod xhr;

use std::fmt;
use std::sync::OnceLock;
use std::time::Duration;

use serde::Serialize;
use serde::de::DeserializeOwned;

pub use multipart::{File, Multipart};

use crate::Cancel;

/// One request. [`send`](Request::send) sends it, only in the browser.
#[derive(Clone, Debug)]
#[must_use = "a request does nothing until `send`"]
pub struct Request {
    method: &'static str,
    url: String,
    headers: Vec<(String, String)>,
    body: Option<Result<Body, HttpError>>,
}

#[derive(Clone, Debug, PartialEq)]
enum Body {
    Json(String),
    Multipart(Form),
}

/// What `send` needs of a form. In the browser, [`Request::multipart`] makes
/// it, so an app that never calls that has no code for it.
#[cfg(target_arch = "wasm32")]
type Form = web_sys::FormData;
#[cfg(not(target_arch = "wasm32"))]
type Form = Multipart;

impl Request {
    /// Reads `url`. A path with one leading `/` is a path of the app and gets
    /// its base path. This is the same for each method.
    pub fn get(url: impl Into<String>) -> Self {
        Self::new("GET", url.into())
    }

    /// Sends a POST to `url`.
    pub fn post(url: impl Into<String>) -> Self {
        Self::new("POST", url.into())
    }

    /// Sends a PUT to `url`.
    pub fn put(url: impl Into<String>) -> Self {
        Self::new("PUT", url.into())
    }

    /// Sends a PATCH to `url`.
    pub fn patch(url: impl Into<String>) -> Self {
        Self::new("PATCH", url.into())
    }

    /// Sends a DELETE to `url`.
    pub fn delete(url: impl Into<String>) -> Self {
        Self::new("DELETE", url.into())
    }

    fn new(method: &'static str, url: String) -> Self {
        Self {
            method,
            url,
            headers: Vec::new(),
            body: None,
        }
    }

    /// Sets a header. The last value of a name counts.
    pub fn header(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.to_owned(), value.to_owned()));
        self
    }

    /// Sends `body` as JSON, with the content type `application/json` unless
    /// [`header`](Request::header) sets another. A browser sends no body with
    /// a GET: [`send`](Request::send) then gives [`HttpError::Network`]. When
    /// `body` cannot be written as JSON, [`send`](Request::send) gives
    /// [`HttpError::Decode`] and sends nothing. The last call of `json` or
    /// [`multipart`](Request::multipart) counts.
    pub fn json(mut self, body: &impl Serialize) -> Self {
        let body = serde_json::to_string(body).map(Body::Json);
        self.body = Some(body.map_err(HttpError::decode));
        self
    }

    /// Sends `form` as `multipart/form-data`. The browser writes the content
    /// type with the boundary, so a `content-type` of
    /// [`header`](Request::header) is not sent. The last call of
    /// [`json`](Request::json) or `multipart` counts. A browser sends no body
    /// with a GET: [`send`](Request::send) then gives [`HttpError::Network`].
    pub fn multipart(mut self, form: Multipart) -> Self {
        #[cfg(target_arch = "wasm32")]
        let form = form
            .into_form_data()
            .map_err(|error| HttpError::Network(fetch::problem(error)));
        #[cfg(not(target_arch = "wasm32"))]
        let form = Ok(form);
        self.body = Some(form.map(Body::Multipart));
        self
    }

    /// Sends the request one time and reads the whole answer. A cancel aborts
    /// it, also while the body of the request or of the answer is on its way.
    /// A redirect is followed.
    ///
    /// # Errors
    ///
    /// [`HttpError::Status`] when the status is not from 200 to 299, and
    /// [`HttpError::Network`] when there is no answer. Outside the browser it
    /// is always an error: a native test uses
    /// [`testing::Calls`](crate::testing::Calls).
    pub async fn send(self, cancel: &Cancel) -> Result<Response, HttpError> {
        let body = self.body.transpose()?;
        send(self.method, &self.url, self.headers, body, cancel).await
    }

    /// The same as [`send`](Request::send), and it reports how much of the
    /// body was sent: [`Write::progress`](crate::Write::progress) and
    /// [`WriteEach::progress`](crate::WriteEach::progress) show it. In a load,
    /// and for a request without a body, there is no progress.
    ///
    /// It uses `XMLHttpRequest` in place of `fetch`. So the browser asks
    /// another origin first, with an `OPTIONS` request (a CORS preflight), also
    /// for a form that `send` sends at once. The text of an
    /// [`HttpError::Network`] does not have the reason.
    ///
    /// # Errors
    ///
    /// Those of [`send`](Request::send).
    pub async fn send_with_progress(self, cancel: &Cancel) -> Result<Response, HttpError> {
        let body = self.body.transpose()?;
        send_with_progress(self.method, &self.url, self.headers, body, cancel).await
    }
}

#[cfg(target_arch = "wasm32")]
async fn send(
    method: &str,
    url: &str,
    headers: Vec<(String, String)>,
    body: Option<Body>,
    cancel: &Cancel,
) -> Result<Response, HttpError> {
    let headers = with_type(body.as_ref(), headers);
    let body = body.map(|body| match body {
        Body::Json(text) => text.into(),
        Body::Multipart(form) => form.into(),
    });
    let signal = cancel.abort_signal();
    let answer = fetch::fetch(method, url, &headers, body.as_ref(), &signal)
        .await
        .map_err(HttpError::Network)?;
    let bytes = answer.bytes().await.map_err(HttpError::Network)?;
    read_answer(answer.status(), answer.headers(), bytes, fetch::now())
}

#[cfg(target_arch = "wasm32")]
async fn send_with_progress(
    method: &str,
    url: &str,
    headers: Vec<(String, String)>,
    body: Option<Body>,
    cancel: &Cancel,
) -> Result<Response, HttpError> {
    let headers = with_type(body.as_ref(), headers);
    let answer = xhr::send(method, url, &headers, body.as_ref(), cancel).await;
    let (status, headers, bytes) = answer.map_err(HttpError::Network)?;
    read_answer(status, headers, bytes, fetch::now())
}

/// The answer, or the error of its status. `now` is the time since 1970.
#[cfg(any(test, target_arch = "wasm32"))]
fn read_answer(
    status: u16,
    headers: Vec<(String, String)>,
    bytes: Vec<u8>,
    now: Duration,
) -> Result<Response, HttpError> {
    let answer = Response {
        status,
        headers,
        bytes,
        lossy: OnceLock::new(),
    };
    if is_good(status) {
        return Ok(answer);
    }
    let after = answer.header("retry-after");
    Err(HttpError::Status {
        status,
        body: answer.text().to_owned(),
        retry_after: after.and_then(|value| date::retry_after(value, now)),
    })
}

/// The headers in the text that an `XMLHttpRequest` gives: a line for each
/// name, with CRLF at its end.
#[cfg(any(test, target_arch = "wasm32"))]
fn header_lines(text: &str) -> Vec<(String, String)> {
    let lines = text.split("\r\n");
    let pairs = lines.filter_map(|line| line.split_once(": "));
    pairs
        .map(|(name, value)| (name.to_owned(), value.to_owned()))
        .collect()
}

/// The headers of the app with the content type of the body. The one of the
/// app comes later, so it wins, but not over the boundary of a form.
#[cfg(any(test, target_arch = "wasm32"))]
fn with_type(body: Option<&Body>, mut headers: Vec<(String, String)>) -> Vec<(String, String)> {
    match body {
        Some(Body::Json(_)) => {
            let json = ("content-type".to_owned(), "application/json".to_owned());
            headers.insert(0, json);
        }
        Some(Body::Multipart(_)) => {
            headers.retain(|(name, _)| !name.eq_ignore_ascii_case("content-type"));
        }
        None => {}
    }
    headers
}

#[cfg(not(target_arch = "wasm32"))]
async fn send(
    method: &str,
    url: &str,
    _: Vec<(String, String)>,
    _: Option<Body>,
    _: &Cancel,
) -> Result<Response, HttpError> {
    Err(HttpError::Network(format!(
        "{method} {url} needs a browser"
    )))
}

#[cfg(not(target_arch = "wasm32"))]
use send as send_with_progress;

/// Whether an answer with this status is one, and not an error.
pub(crate) fn is_good(status: u16) -> bool {
    (200..300).contains(&status)
}

/// An answer with a status from 200 to 299.
#[derive(Clone)]
pub struct Response {
    status: u16,
    headers: Vec<(String, String)>,
    bytes: Vec<u8>,
    /// The text of bytes that are not UTF-8, when somebody asked for it.
    lossy: OnceLock<String>,
}

impl Response {
    /// An answer for a native test, for example of
    /// [`testing::Calls`](crate::testing::Calls).
    ///
    /// # Panics
    ///
    /// When `status` is not from 200 to 299: that is an [`HttpError::Status`].
    #[must_use]
    #[track_caller]
    pub fn new(status: u16, body: impl Into<Vec<u8>>) -> Self {
        assert!(
            is_good(status),
            "a `Response` has a status from 200 to 299, not {status}"
        );
        Self {
            status,
            headers: Vec::new(),
            bytes: body.into(),
            lossy: OnceLock::new(),
        }
    }

    /// Adds a header, for a native test. The last value of a name counts.
    #[must_use]
    pub fn with_header(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.to_owned(), value.to_owned()));
        self
    }

    /// The status, from 200 to 299.
    #[must_use]
    pub fn status(&self) -> u16 {
        self.status
    }

    /// The value of a header, in any case of its name. Values of a header that
    /// came more than once are joined with `, `.
    ///
    /// From another origin the browser shows `content-type` and a few more. It
    /// shows another one, such as `content-disposition`, when the server lists
    /// it in `Access-Control-Expose-Headers`. It never shows `set-cookie`.
    #[must_use]
    pub fn header(&self, name: &str) -> Option<&str> {
        let mut headers = self.headers.iter().rev();
        let (_, value) = headers.find(|(key, _)| key.eq_ignore_ascii_case(name))?;
        Some(value)
    }

    /// The body, which can be empty.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// The body, without a copy.
    #[must_use]
    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }

    /// The body as UTF-8 text, which can be empty. It has no byte order mark
    /// at the start, and U+FFFD in place of bytes that are not UTF-8.
    #[must_use]
    pub fn text(&self) -> &str {
        let bytes = self.bytes.strip_prefix(b"\xef\xbb\xbf");
        let bytes = bytes.unwrap_or(&self.bytes);
        std::str::from_utf8(bytes).unwrap_or_else(|_| {
            self.lossy
                .get_or_init(|| String::from_utf8_lossy(bytes).into_owned())
        })
    }

    /// Reads the body as JSON.
    ///
    /// # Errors
    ///
    /// [`HttpError::Decode`] when it is not the JSON of a `T`. An empty body,
    /// as of a 204, is not JSON.
    pub fn json<T: DeserializeOwned>(&self) -> Result<T, HttpError> {
        serde_json::from_str(self.text()).map_err(HttpError::decode)
    }
}

/// The same status, headers and bytes.
impl PartialEq for Response {
    fn eq(&self, other: &Self) -> bool {
        self.status == other.status && self.headers == other.headers && self.bytes == other.bytes
    }
}

impl Eq for Response {}

/// The text, or the size when the body is not UTF-8.
impl fmt::Debug for Response {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut all = f.debug_struct("Response");
        all.field("status", &self.status)
            .field("headers", &self.headers);
        match std::str::from_utf8(&self.bytes) {
            Ok(text) => all.field("text", &text),
            Err(_) => all.field("size", &self.bytes.len()),
        };
        all.finish()
    }
}

/// Why a request has no good answer. A test can make one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HttpError {
    /// There is no answer: the server cannot be reached, the connection was
    /// lost, or the browser refused the request. The text is for a log. The
    /// server can still have done what a write asked for.
    Network(String),
    /// The server answered with a status outside 200 to 299.
    Status {
        /// The status.
        status: u16,
        /// The body, which can be empty.
        body: String,
        /// The time to wait, from the header `Retry-After`: seconds, or a date
        /// against the clock of the browser. From another
        /// origin it is `None`, unless the server lists the header in
        /// `Access-Control-Expose-Headers`.
        retry_after: Option<Duration>,
    },
    /// A body is not the expected JSON, or the body of the request cannot be
    /// written as JSON. The text is for a log.
    Decode(String),
}

impl HttpError {
    #[allow(clippy::needless_pass_by_value)]
    fn decode(error: serde_json::Error) -> Self {
        Self::Decode(error.to_string())
    }

    /// The body of a [`Status`](HttpError::Status) as the error type of the
    /// app, or `None` when it is not one.
    #[must_use]
    pub fn json<B: DeserializeOwned>(&self) -> Option<B> {
        match self {
            Self::Status { body, .. } => serde_json::from_str(body).ok(),
            Self::Network(_) | Self::Decode(_) => None,
        }
    }
}

impl fmt::Display for HttpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Network(problem) => write!(f, "no answer: {problem}"),
            Self::Status { status, .. } => {
                write!(f, "the server answered with the status {status}")
            }
            Self::Decode(problem) => write!(f, "not the expected JSON: {problem}"),
        }
    }
}

impl std::error::Error for HttpError {}

#[cfg(test)]
mod tests;
