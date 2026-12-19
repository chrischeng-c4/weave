//! The development mode: the browser loads the page again after the server
//! starts again with another build.

use std::convert::Infallible;

use axum::body::Body;
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use axum::response::{IntoResponse, Response};
use futures_util::{StreamExt, stream};

/// The path of the event stream.
pub(crate) const EVENTS: &str = "/_weave/dev/events";

/// The build goes into a script, so it keeps only the characters that cannot
/// end the string or the tag.
pub(crate) fn build_id(build: &str) -> String {
    build
        .chars()
        .filter(|character| {
            character.is_ascii_alphanumeric() || *character == '_' || *character == '-'
        })
        .collect()
}

/// The code of the script of a page. It reads the build of the server from the event
/// stream. When the build is not the build of the page, it loads the page
/// again. When the server is away, it connects again.
///
/// A browser keeps a page that the reader leaves, and its connection with it.
/// So the script closes the stream and drops a retry that waits when the page
/// is hidden to be kept, and connects again when the page is shown.
pub(crate) fn script(build: &str, base_path: &str) -> String {
    let events = format!("{base_path}{EVENTS}");
    format!(
        "(()=>{{const b=\"{build}\";let s,t;const c=()=>{{s=new EventSource(\"{events}\");s.onmessage=e=>{{if(e.data!==b)location.reload()}};s.onerror=()=>{{if(s.readyState===2)t=setTimeout(c,500)}}}};addEventListener(\"pagehide\",e=>{{if(e.persisted){{s.close();clearTimeout(t)}}}});addEventListener(\"pageshow\",e=>{{if(e.persisted)c()}});c()}})();"
    )
}

/// The event stream: one event with the build, then nothing. The connection
/// stays open until the server stops.
pub(crate) fn events(build: &str) -> Response {
    let first = format!("retry: 300\ndata: {build}\n\n");
    let body = stream::once(async move { Ok::<_, Infallible>(first) }).chain(stream::pending());
    (
        [
            (CONTENT_TYPE, "text/event-stream"),
            (CACHE_CONTROL, "no-cache"),
        ],
        Body::from_stream(body),
    )
        .into_response()
}
