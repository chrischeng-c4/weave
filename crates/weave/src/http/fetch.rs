//! One `fetch` of the browser, for [`Request`](super::Request) and for a call
//! of a server function.

use std::time::Duration;

use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{AbortController, AbortSignal, Headers, RequestInit, Response};

use crate::base_path;

/// What the server answered. The body is still on its way.
pub(crate) struct Answer(Response);

impl Answer {
    pub(crate) fn status(&self) -> u16 {
        self.0.status()
    }

    /// Reads the whole body as text.
    pub(crate) async fn text(&self) -> Result<String, String> {
        let text = JsFuture::from(self.0.text().map_err(problem)?)
            .await
            .map_err(problem)?;
        Ok(text.as_string().unwrap_or_default())
    }

    /// Reads the whole body.
    pub(super) async fn bytes(&self) -> Result<Vec<u8>, String> {
        let buffer = JsFuture::from(self.0.array_buffer().map_err(problem)?)
            .await
            .map_err(problem)?;
        Ok(js_sys::Uint8Array::new(&buffer).to_vec())
    }

    /// Each header that the browser shows.
    pub(super) fn headers(&self) -> Vec<(String, String)> {
        pairs(&self.0.headers())
    }
}

/// The names and the values.
pub(super) fn pairs(headers: &Headers) -> Vec<(String, String)> {
    let pairs = headers.entries().into_iter().filter_map(Result::ok);
    pairs
        .filter_map(|pair| {
            let pair: js_sys::Array = pair.unchecked_into();
            Some((pair.get(0).as_string()?, pair.get(1).as_string()?))
        })
        .collect()
}

/// The headers of a request. The last value of a name counts.
pub(super) fn request_headers(headers: &[(String, String)]) -> Result<Headers, String> {
    let all = Headers::new().map_err(problem)?;
    for (name, value) in headers {
        all.set(name, value).map_err(problem)?;
    }
    Ok(all)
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

/// Asks `url`, with the base path before a path of the app, and waits for the
/// status and the headers. The signal also stops the body of the answer. The
/// error is for a log.
pub(crate) async fn fetch(
    method: &str,
    url: &str,
    headers: &[(String, String)],
    body: Option<&JsValue>,
    signal: &AbortSignal,
) -> Result<Answer, String> {
    let window = web_sys::window().ok_or("there is no window")?;
    let all = request_headers(headers)?;
    let init = RequestInit::new();
    init.set_method(method);
    init.set_headers(&all);
    init.set_signal(Some(signal));
    if let Some(body) = body {
        init.set_body(body);
    }
    let promise = window.fetch_with_str_and_init(&base_path::in_browser(url), &init);
    let response = JsFuture::from(promise).await.map_err(problem)?;
    Ok(Answer(response.unchecked_into()))
}

/// The time since 1970 by the clock of the browser.
pub(super) fn now() -> Duration {
    Duration::from_secs_f64((js_sys::Date::now() / 1000.0).max(0.0))
}

/// The text of a JavaScript error. `Debug` of it can have the stack too.
#[allow(clippy::needless_pass_by_value)]
pub(super) fn problem(error: JsValue) -> String {
    error
        .dyn_ref::<js_sys::Error>()
        .map_or_else(|| format!("{error:?}"), |error| error.message().into())
}
