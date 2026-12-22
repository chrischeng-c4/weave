//! One `fetch` of the browser, for [`Request`](super::Request) and for a call
//! of a server function.

use std::time::Duration;

use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{AbortController, AbortSignal, Headers, RequestInit, Response};

use crate::base_path;

/// What the server answered.
pub(crate) struct Answer {
    pub(crate) status: u16,
    pub(crate) text: String,
    pub(super) retry_after: Option<String>,
}

impl Answer {
    /// Whether the status is from 200 to 299.
    pub(crate) fn is_ok(&self) -> bool {
        (200..300).contains(&self.status)
    }
}

/// Aborts its request when it is dropped. After the answer that does nothing.
pub(crate) struct AbortOnDrop(AbortController);

impl AbortOnDrop {
    pub(crate) fn new() -> Result<Self, String> {
        AbortController::new().map(Self).map_err(problem)
    }

    pub(crate) fn signal(&self) -> AbortSignal {
        self.0.signal()
    }
}

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Asks `url`, with the base path before a path of the app, and reads the
/// whole answer. The error is for a log.
pub(crate) async fn fetch(
    method: &str,
    url: &str,
    headers: &[(String, String)],
    body: Option<&str>,
    signal: &AbortSignal,
) -> Result<Answer, String> {
    let window = web_sys::window().ok_or("there is no window")?;
    let all = Headers::new().map_err(problem)?;
    for (name, value) in headers {
        all.set(name, value).map_err(problem)?;
    }
    let init = RequestInit::new();
    init.set_method(method);
    init.set_headers(&all);
    init.set_signal(Some(signal));
    if let Some(body) = body {
        init.set_body(&JsValue::from_str(body));
    }
    let promise = window.fetch_with_str_and_init(&base_path::in_browser(url), &init);
    let response: Response = JsFuture::from(promise)
        .await
        .map_err(problem)?
        .unchecked_into();
    let text = JsFuture::from(response.text().map_err(problem)?)
        .await
        .map_err(problem)?;
    Ok(Answer {
        status: response.status(),
        text: text.as_string().unwrap_or_default(),
        retry_after: response.headers().get("retry-after").ok().flatten(),
    })
}

/// The time since 1970 by the clock of the browser.
pub(super) fn now() -> Duration {
    Duration::from_secs_f64((js_sys::Date::now() / 1000.0).max(0.0))
}

/// The text of a JavaScript error. `Debug` of it can have the stack too.
#[allow(clippy::needless_pass_by_value)]
fn problem(error: JsValue) -> String {
    error
        .dyn_ref::<js_sys::Error>()
        .map_or_else(|| format!("{error:?}"), |error| error.message().into())
}
