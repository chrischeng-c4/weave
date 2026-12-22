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
//! in [ADR 0028](https://github.com/chrischeng-c4/weave/blob/main/docs/adr/0028-loading-and-timers.md).

#[cfg(any(test, target_arch = "wasm32"))]
mod date;
#[cfg(target_arch = "wasm32")]
pub(crate) mod fetch;

use std::fmt;
use std::time::Duration;

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::Cancel;

/// One request. [`send`](Request::send) sends it, only in the browser.
#[derive(Clone, Debug)]
#[must_use = "a request does nothing until `send`"]
pub struct Request {
    method: &'static str,
    url: String,
    headers: Vec<(String, String)>,
    body: Option<Result<String, HttpError>>,
}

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
    /// [`HttpError::Decode`] and sends nothing.
    pub fn json(mut self, body: &impl Serialize) -> Self {
        self.body = Some(serde_json::to_string(body).map_err(HttpError::decode));
        self
    }

    /// Sends the request one time and reads the whole answer. A cancel aborts
    /// it. A redirect is followed.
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
}

#[cfg(target_arch = "wasm32")]
async fn send(
    method: &str,
    url: &str,
    headers: Vec<(String, String)>,
    body: Option<String>,
    cancel: &Cancel,
) -> Result<Response, HttpError> {
    let mut all = Vec::new();
    if body.is_some() {
        all.push(("content-type".to_owned(), "application/json".to_owned()));
    }
    all.extend(headers);
    let answer = fetch::fetch(method, url, &all, body.as_deref(), &cancel.abort_signal())
        .await
        .map_err(HttpError::Network)?;
    if is_good(answer.status) {
        return Ok(Response::new(answer.status, answer.text));
    }
    let after = answer.retry_after;
    Err(HttpError::Status {
        status: answer.status,
        body: answer.text,
        retry_after: after.and_then(|value| date::retry_after(&value, fetch::now())),
    })
}

#[cfg(not(target_arch = "wasm32"))]
async fn send(
    method: &str,
    url: &str,
    _: Vec<(String, String)>,
    _: Option<String>,
    _: &Cancel,
) -> Result<Response, HttpError> {
    Err(HttpError::Network(format!(
        "{method} {url} needs a browser"
    )))
}

/// Whether an answer with this status is one, and not an error.
#[cfg(any(test, target_arch = "wasm32"))]
pub(crate) fn is_good(status: u16) -> bool {
    (200..300).contains(&status)
}

/// An answer with a status from 200 to 299.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Response {
    status: u16,
    text: String,
}

impl Response {
    #[cfg(any(test, target_arch = "wasm32"))]
    fn new(status: u16, text: String) -> Self {
        Self { status, text }
    }

    /// The status, from 200 to 299.
    #[must_use]
    pub fn status(&self) -> u16 {
        self.status
    }

    /// The body, which can be empty.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Reads the body as JSON.
    ///
    /// # Errors
    ///
    /// [`HttpError::Decode`] when it is not the JSON of a `T`. An empty body,
    /// as of a 204, is not JSON.
    pub fn json<T: DeserializeOwned>(&self) -> Result<T, HttpError> {
        serde_json::from_str(&self.text).map_err(HttpError::decode)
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
