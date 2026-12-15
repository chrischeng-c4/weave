//! Server functions (`#[server]`): shared error type, SSR route descriptor,
//! and browser `fetch` client.

use std::fmt;

use serde::{Deserialize, Serialize};

#[cfg(feature = "ssr")]
use std::future::Future;
#[cfg(feature = "ssr")]
use std::pin::Pin;
#[cfg(feature = "ssr")]
use std::sync::Arc;

#[cfg(feature = "ssr")]
use crate::page::PageRequest;

/// The error returned by a `#[server]` function.
///
/// Serializes to JSON over the wire as `{"status": 422, "message": "..."}` so
/// islands receive both the HTTP status code and the message.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerFnError {
    status: u16,
    message: String,
}

impl ServerFnError {
    /// Creates an error with status 500 (Internal Server Error).
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            status: 500,
            message: message.into(),
        }
    }

    /// Creates an error with an explicit HTTP status code.
    pub fn with_status(status: u16, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
        }
    }

    /// Creates a 400 Bad Request error.
    pub fn bad_request(message: impl Into<String>) -> Self {
        Self::with_status(400, message)
    }

    /// Creates a 401 Unauthorized error.
    pub fn unauthorized(message: impl Into<String>) -> Self {
        Self::with_status(401, message)
    }

    /// Creates a 403 Forbidden error.
    pub fn forbidden(message: impl Into<String>) -> Self {
        Self::with_status(403, message)
    }

    /// Creates a 404 Not Found error.
    pub fn not_found(message: impl Into<String>) -> Self {
        Self::with_status(404, message)
    }

    /// Creates a 422 Unprocessable Entity error.
    pub fn unprocessable(message: impl Into<String>) -> Self {
        Self::with_status(422, message)
    }

    /// The HTTP status code of this error.
    pub fn status(&self) -> u16 {
        self.status
    }

    /// The human-readable error message.
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for ServerFnError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ServerFnError {}

impl From<String> for ServerFnError {
    fn from(message: String) -> Self {
        Self::new(message)
    }
}

impl From<&str> for ServerFnError {
    fn from(message: &str) -> Self {
        Self::new(message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn server_fn_error_constructors_display_and_conversions() {
        assert_eq!(ServerFnError::new("err").status(), 500);
        assert_eq!(ServerFnError::bad_request("bad").status(), 400);
        assert_eq!(ServerFnError::unauthorized("unauth").status(), 401);
        assert_eq!(ServerFnError::forbidden("forbid").status(), 403);
        assert_eq!(ServerFnError::not_found("gone").status(), 404);
        assert_eq!(ServerFnError::unprocessable("nope").status(), 422);
        let from_str: ServerFnError = "oops".into();
        assert_eq!(from_str.status(), 500);
        assert_eq!(from_str.message(), "oops");
        assert_eq!(from_str.to_string(), "oops");
        let from_string: ServerFnError = String::from("boom").into();
        assert_eq!(from_string.message(), "boom");
    }
}

#[cfg(feature = "ssr")]
pub(crate) type ServerFnFuture =
    Pin<Box<dyn Future<Output = Result<Vec<u8>, ServerFnError>> + Send>>;

#[cfg(feature = "ssr")]
pub(crate) type ServerFnHandler = Arc<dyn Fn(PageRequest, Vec<u8>) -> ServerFnFuture + Send + Sync>;

/// Registration descriptor for a `#[server]` function.
///
/// The `#[server]` macro generates a helper returning `ServerFnRoute`, and
/// `weave-build` registers it on [`crate::App`] via [`crate::App::server_fn`].
#[cfg(feature = "ssr")]
#[derive(Clone)]
pub struct ServerFnRoute {
    pub(crate) path: &'static str,
    pub(crate) handler: ServerFnHandler,
}

#[cfg(feature = "ssr")]
impl ServerFnRoute {
    /// Builds a `ServerFnRoute` for `path` from a typed async function.
    pub fn new<A, R, F, Fut>(path: &'static str, call: F) -> Self
    where
        A: serde::de::DeserializeOwned + Send + 'static,
        R: Serialize + Send + 'static,
        F: Fn(PageRequest, A) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<R, ServerFnError>> + Send + 'static,
    {
        let call = Arc::new(call);
        Self {
            path,
            handler: Arc::new(move |req, body| {
                let call = Arc::clone(&call);
                Box::pin(async move {
                    let slice = if body.is_empty() {
                        b"{}".as_slice()
                    } else {
                        body.as_slice()
                    };
                    let args: A = serde_json::from_slice(slice).map_err(|error| {
                        ServerFnError::bad_request(format!(
                            "invalid server function arguments: {error}"
                        ))
                    })?;
                    let value = call(req, args).await?;
                    serde_json::to_vec(&value).map_err(|error| {
                        ServerFnError::new(format!(
                            "failed to encode server function response: {error}"
                        ))
                    })
                })
            }),
        }
    }

    /// The HTTP POST path of this server function, for example `/_weave/fn/add_todo`.
    pub fn path(&self) -> &'static str {
        self.path
    }
}

/// Invokes a server function from the browser (`wasm32`) using `fetch`.
#[cfg(all(not(feature = "ssr"), target_arch = "wasm32"))]
pub async fn call<A, R>(path: &str, args: &A) -> Result<R, ServerFnError>
where
    A: Serialize,
    R: serde::de::DeserializeOwned,
{
    use wasm_bindgen::JsCast;
    use wasm_bindgen::JsValue;
    use wasm_bindgen_futures::JsFuture;
    use web_sys::{Headers, Request, RequestCredentials, RequestInit, Response};

    let window = web_sys::window().ok_or_else(|| ServerFnError::new("window is not available"))?;
    let base_path = window
        .document()
        .and_then(|doc| {
            doc.query_selector("meta[name=\"weave-base-path\"]")
                .ok()
                .flatten()
        })
        .and_then(|el| el.get_attribute("content"))
        .unwrap_or_default();
    let base_path = base_path.trim().trim_end_matches('/');
    let url = if base_path.is_empty() {
        path.to_owned()
    } else {
        format!("{base_path}{path}")
    };

    let body = serde_json::to_string(args).map_err(|error| {
        ServerFnError::bad_request(format!("failed to serialize args: {error}"))
    })?;

    let headers =
        Headers::new().map_err(|_| ServerFnError::new("failed to construct request headers"))?;
    headers
        .set("content-type", "application/json")
        .map_err(|_| ServerFnError::new("failed to set content-type header"))?;
    headers
        .set("accept", "application/json")
        .map_err(|_| ServerFnError::new("failed to set accept header"))?;

    let init = RequestInit::new();
    init.set_method("POST");
    init.set_headers(&headers);
    init.set_credentials(RequestCredentials::SameOrigin);
    init.set_body(&JsValue::from_str(&body));

    let request = Request::new_with_str_and_init(&url, &init)
        .map_err(|error| ServerFnError::new(format!("failed to create request: {error:?}")))?;

    let response_value = JsFuture::from(window.fetch_with_request(&request))
        .await
        .map_err(|error| ServerFnError::new(format!("network error: {error:?}")))?;
    let response: Response = response_value
        .dyn_into()
        .map_err(|_| ServerFnError::new("unexpected fetch response type"))?;

    let text_promise = response
        .text()
        .map_err(|_| ServerFnError::new("failed to read response body"))?;
    let text_value = JsFuture::from(text_promise)
        .await
        .map_err(|_| ServerFnError::new("failed to await response body"))?;
    let text = text_value.as_string().unwrap_or_default();

    if response.ok() {
        serde_json::from_str::<R>(&text).map_err(|error| {
            ServerFnError::new(format!("failed to decode server response: {error}"))
        })
    } else {
        let status = response.status();
        let err = serde_json::from_str::<ServerFnError>(&text)
            .unwrap_or_else(|_| ServerFnError::with_status(status, text));
        Err(err)
    }
}

/// Fallback when compiled without `ssr` on a non-`wasm32` target.
#[cfg(all(not(feature = "ssr"), not(target_arch = "wasm32")))]
pub async fn call<A, R>(_path: &str, _args: &A) -> Result<R, ServerFnError>
where
    A: Serialize,
    R: serde::de::DeserializeOwned,
{
    Err(ServerFnError::new(
        "server functions require wasm32 in hydrate mode",
    ))
}
