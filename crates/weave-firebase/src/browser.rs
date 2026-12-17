//! The browser half: an island gets the App Check token and sends it.
//!
//! The functions exist on each target, so an island needs no `cfg`. Only the
//! build for the browser does the work. On the server an event handler never
//! runs, so the functions there do nothing.

use std::fmt;

/// Why the browser has no App Check token, or no answer.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum TokenError {
    /// The script of [`crate::Firebase::script`] has not run on this page, or
    /// has not finished yet.
    NotReady,
    /// Firebase gave no token. The text is the message of Firebase. App Check
    /// can be off, or the provider refused the browser.
    Refused(String),
    /// The token is there, but the request failed. The text is the message of
    /// the browser.
    Request(String),
}

impl fmt::Display for TokenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotReady => f.write_str("Firebase is not ready on this page"),
            Self::Refused(message) => write!(f, "Firebase gave no token: {message}"),
            Self::Request(message) => write!(f, "the request failed: {message}"),
        }
    }
}

impl std::error::Error for TokenError {}

/// The answer of the server to [`get_with_app_check`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reply {
    /// The HTTP status.
    pub status: u16,
    /// The body as text.
    pub body: String,
}

/// The App Check token of this browser. Firebase keeps the token and renews
/// it, so a call is cheap.
///
/// Send the token in the header [`crate::HEADER`]. Do not put it in a URL.
///
/// # Errors
///
/// See [`TokenError`].
#[allow(clippy::unused_async)] // The server build has nothing to wait for.
pub async fn app_check_token() -> Result<String, TokenError> {
    #[cfg(target_arch = "wasm32")]
    {
        js::token().await
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        Err(TokenError::NotReady)
    }
}

/// Sends a `GET` request to `url` of this site, with the App Check token in
/// the header [`crate::HEADER`].
///
/// A status such as 401 is an answer, not an error: read [`Reply::status`].
///
/// # Errors
///
/// See [`TokenError`].
#[allow(clippy::unused_async)] // The server build has nothing to wait for.
pub async fn get_with_app_check(url: &str) -> Result<Reply, TokenError> {
    #[cfg(target_arch = "wasm32")]
    {
        js::get(url).await
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = url;
        Err(TokenError::NotReady)
    }
}

/// Runs a future in the browser. Use it in an event handler of an island: the
/// handler is not `async`, and the token comes from a promise.
///
/// On the server the future is dropped: no event handler runs there.
pub fn spawn_local<F>(future: F)
where
    F: Future<Output = ()> + 'static,
{
    #[cfg(target_arch = "wasm32")]
    wasm_bindgen_futures::spawn_local(future);
    #[cfg(not(target_arch = "wasm32"))]
    drop(future);
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::{Reply, TokenError, app_check_token, get_with_app_check, spawn_local};

    #[tokio::test]
    async fn server_stubs_and_error_display_behave_consistently() {
        assert_eq!(
            TokenError::NotReady.to_string(),
            "Firebase is not ready on this page"
        );
        assert_eq!(
            TokenError::Refused("denied".into()).to_string(),
            "Firebase gave no token: denied"
        );
        assert_eq!(
            TokenError::Request("timeout".into()).to_string(),
            "the request failed: timeout"
        );
        assert_eq!(app_check_token().await, Err(TokenError::NotReady));
        assert_eq!(get_with_app_check("/api").await, Err(TokenError::NotReady));
        let reply = Reply {
            status: 200,
            body: "ok".into(),
        };
        assert_eq!(reply.status, 200);
    }

    #[tokio::test]
    async fn the_server_drops_browser_tasks_without_polling_or_retaining_them() {
        use std::{cell::Cell, rc::Rc};
        async fn mark_started(runs: Rc<Cell<usize>>) {
            runs.set(runs.get() + 1);
        }
        let runs = Rc::new(Cell::new(0));
        let task = mark_started(Rc::clone(&runs));
        assert_eq!(Rc::strong_count(&runs), 2);
        spawn_local(task);
        assert_eq!(Rc::strong_count(&runs), 1);
        assert_eq!(runs.get(), 0);

        // Poll the same task directly as a positive control.
        mark_started(Rc::clone(&runs)).await;
        assert_eq!(runs.get(), 1);
    }
}

#[cfg(target_arch = "wasm32")]
mod js {
    use js_sys::{Function, Object, Promise, Reflect};
    use wasm_bindgen::{JsCast, JsValue};
    use wasm_bindgen_futures::JsFuture;

    use super::{Reply, TokenError};
    use crate::config::HEADER;

    /// The text of a JavaScript error.
    fn message(error: &JsValue) -> String {
        error
            .dyn_ref::<js_sys::Error>()
            .map(|error| String::from(error.message()))
            .or_else(|| error.as_string())
            .unwrap_or_else(|| "unknown error".to_owned())
    }

    /// The function `name` of `object`.
    fn function(object: &JsValue, name: &str) -> Option<Function> {
        Reflect::get(object, &JsValue::from_str(name))
            .ok()?
            .dyn_into()
            .ok()
    }

    /// Calls a function that gives a promise, and waits for the value.
    async fn wait(call: Result<JsValue, JsValue>) -> Result<JsValue, JsValue> {
        JsFuture::from(Promise::resolve(&call?)).await
    }

    pub(super) async fn token() -> Result<String, TokenError> {
        let global = JsValue::from(js_sys::global());
        let api = Reflect::get(&global, &JsValue::from_str("__weaveFirebase"))
            .ok()
            .filter(JsValue::is_object)
            .ok_or(TokenError::NotReady)?;
        let token = function(&api, "token").ok_or(TokenError::NotReady)?;
        let refused = |error: JsValue| TokenError::Refused(message(&error));
        let value = wait(token.call0(&api)).await.map_err(refused)?;
        value
            .as_string()
            .filter(|token| !token.is_empty())
            .ok_or_else(|| TokenError::Refused("the token is not text".to_owned()))
    }

    pub(super) async fn get(url: &str) -> Result<Reply, TokenError> {
        let token = token().await?;
        let failed = |error: JsValue| TokenError::Request(message(&error));
        let headers = Object::new();
        Reflect::set(&headers, &JsValue::from_str(HEADER), &token.into()).map_err(failed)?;
        let init = Object::new();
        Reflect::set(&init, &JsValue::from_str("headers"), &headers).map_err(failed)?;

        let global = JsValue::from(js_sys::global());
        let fetch = function(&global, "fetch")
            .ok_or_else(|| TokenError::Request("this browser has no fetch".to_owned()))?;
        let response = wait(fetch.call2(&global, &JsValue::from_str(url), &init))
            .await
            .map_err(failed)?;
        let status = Reflect::get(&response, &JsValue::from_str("status"))
            .ok()
            .and_then(|status| status.as_f64())
            .map_or(0, |status| status as u16);
        let text = function(&response, "text")
            .ok_or_else(|| TokenError::Request("the answer has no text".to_owned()))?;
        let body = wait(text.call0(&response)).await.map_err(failed)?;
        Ok(Reply {
            status,
            body: body.as_string().unwrap_or_default(),
        })
    }
}
