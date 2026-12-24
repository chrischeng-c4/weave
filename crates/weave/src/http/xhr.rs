//! One `XMLHttpRequest` of the browser, which says how much of the body was
//! sent. Only an app that calls
//! [`send_with_progress`](super::Request::send_with_progress) has this code.

use std::cell::RefCell;
use std::rc::Rc;

use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{ProgressEvent, XmlHttpRequest, XmlHttpRequestResponseType, XmlHttpRequestUpload};

use super::fetch::{pairs, problem, request_headers};
use super::{Body, header_lines};
use crate::{Cancel, Progress, base_path};

/// The status, the headers and the body of an answer.
type Answer = (u16, Vec<(String, String)>, Vec<u8>);

/// Reports the progress of an upload until it is dropped.
struct Listener {
    upload: XmlHttpRequestUpload,
    // A reader of the progress can drop this while the closure runs:
    // wasm-bindgen then frees the closure when it returns.
    _report: Closure<dyn Fn(ProgressEvent)>,
}

impl Listener {
    fn new(upload: XmlHttpRequestUpload, cancel: &Cancel) -> Self {
        let cancel = cancel.clone();
        let report = Closure::<dyn Fn(ProgressEvent)>::new(move |event: ProgressEvent| {
            cancel.report_progress(Progress {
                sent: bytes(event.loaded()),
                total: bytes(event.total()),
            });
        });
        let function = Some(report.as_ref().unchecked_ref());
        upload.set_onprogress(function);
        // The event at the end of the upload has the total.
        upload.set_onload(function);
        Self {
            upload,
            _report: report,
        }
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.upload.set_onprogress(None);
        self.upload.set_onload(None);
    }
}

/// The browser gives a whole number below 2^53.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn bytes(number: f64) -> u64 {
    number as u64
}

/// Sends one request, with the base path before a path of the app, and waits
/// for the whole answer. A cancel aborts it. The error is for a log.
pub(super) async fn send(
    method: &str,
    url: &str,
    headers: &[(String, String)],
    body: Option<&Body>,
    cancel: &Cancel,
) -> Result<Answer, String> {
    // The browser would send the request without its body.
    if method == "GET" && body.is_some() {
        return Err("a GET has no body".to_owned());
    }
    let request = XmlHttpRequest::new().map_err(problem)?;
    let open = request.open(method, &base_path::in_browser(url));
    open.map_err(problem)?;
    request.set_response_type(XmlHttpRequestResponseType::Arraybuffer);
    // A second value of a name would be added to the first one here.
    for (name, value) in pairs(&request_headers(headers)?) {
        let set = request.set_request_header(&name, &value);
        set.map_err(problem)?;
    }
    let _listener = Listener::new(request.upload().map_err(problem)?, cancel);
    // The last event, after an answer and after an error.
    let end = js_sys::Promise::new(&mut |resolve, _| request.set_onloadend(Some(&resolve)));
    // The signal keeps its functions until the end of the call. A call can send
    // many requests, so the function lets go of one that is over.
    let running = Rc::new(RefCell::new(Some(request.clone())));
    let to_abort = Rc::clone(&running);
    cancel.on_cancel(move || {
        // The abort calls listeners: no borrow is held.
        let request = to_abort.take();
        if let Some(request) = request {
            let _ = request.abort();
        }
    });
    if cancel.is_cancelled() {
        return Err("the request was cancelled".to_owned());
    }
    let sent = match body {
        Some(Body::Json(text)) => request.send_with_opt_str(Some(text)),
        Some(Body::Multipart(form)) => request.send_with_opt_form_data(Some(form)),
        None => request.send(),
    };
    sent.map_err(problem)?;
    JsFuture::from(end).await.map_err(problem)?;
    running.take();
    let status = request.status().map_err(problem)?;
    if status == 0 {
        // The console of the browser has the reason.
        return Err("the browser gives no reason".to_owned());
    }
    let headers = request.get_all_response_headers().map_err(problem)?;
    let buffer: JsValue = request.response().map_err(problem)?;
    // An empty body is an empty buffer.
    if buffer.is_null() {
        return Err("the browser cannot hold the answer".to_owned());
    }
    let body = js_sys::Uint8Array::new(&buffer).to_vec();
    Ok((status, header_lines(&headers), body))
}
