//! Reads a body to the limit, and reads the rest of a refused body and throws
//! it away, so that the client gets the 413 (ADR 0038).

use axum::body::{Body, Bytes, HttpBody};
use axum::http::header::{CONNECTION, EXPECT};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, Version};
use axum::response::Response;
use http_body::{Frame, SizeHint};
use http_body_util::{BodyExt, LengthLimitError, Limited};
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll};
use tokio::time::Instant;

/// Why a body was not read.
pub(super) enum Unread {
    /// The deadline of the request passed.
    Slow,
    /// Over the limit. With `ended`, the rest of the body was read, and the
    /// connection can take the next request.
    TooLarge {
        ended: bool,
    },
    Broken,
}

/// Reads a body of at most `limit` bytes.
pub(super) async fn read(
    parts: &Parts,
    mut body: Body,
    limit: usize,
    deadline: Option<Instant>,
) -> Result<Bytes, Unread> {
    // The declared length says it before a byte is read.
    if body.size_hint().lower() > limit as u64 {
        let ended =
            !asks_first(parts.version, &parts.headers) && rest(&mut body, limit, deadline).await;
        return Err(Unread::TooLarge { ended });
    }
    let read = Limited::new(&mut body, limit).collect();
    let read = match deadline {
        Some(deadline) => tokio::time::timeout_at(deadline, read)
            .await
            .map_err(|_| Unread::Slow)?,
        None => read.await,
    };
    match read {
        Ok(collected) => Ok(collected.to_bytes()),
        Err(error) if too_large(&*error) => Err(Unread::TooLarge {
            ended: rest(&mut body, limit, deadline).await,
        }),
        Err(_) => Err(Unread::Broken),
    }
}

/// Reads a body that nobody wants, by the bounds of a refused one, and keeps
/// none of it. Gives whether the body ended.
pub(super) async fn discard(
    parts: &Parts,
    mut body: Body,
    limit: usize,
    deadline: Option<Instant>,
) -> bool {
    body.is_end_stream()
        || !asks_first(parts.version, &parts.headers) && rest(&mut body, limit, deadline).await
}

/// Whether the error of the body reader is a size limit. The limit can be a
/// cause of the error, not the error itself.
fn too_large(error: &(dyn std::error::Error + 'static)) -> bool {
    let mut source = Some(error);
    while let Some(error) = source {
        if error.is::<LengthLimitError>() {
            return true;
        }
        source = error.source();
    }
    false
}

/// Whether the client waits for `100 Continue` before it sends the body. The
/// server sends that when it reads the body for the first time. As hyper: not
/// for HTTP/1.0, and the last `expect` counts.
fn asks_first(version: Version, headers: &HeaderMap) -> bool {
    version > Version::HTTP_10
        && headers
            .get_all(EXPECT)
            .iter()
            .next_back()
            .is_some_and(|value| value.as_bytes().eq_ignore_ascii_case(b"100-continue"))
}

/// Reads the rest of a refused body and keeps none of it: at most 20 times
/// `limit` plus 64 KiB, until `deadline`. A rest that is declared larger is not
/// read at all: it would not end, and the answer would only come later. Gives
/// whether the body ended.
async fn rest(body: &mut Body, limit: usize, deadline: Option<Instant>) -> bool {
    let mut left = limit.saturating_mul(20).saturating_add(64 * 1024);
    // With a declared length, the lower bound is what is left of it.
    if body.size_hint().lower() > left as u64 {
        return false;
    }
    let read = async {
        while let Some(frame) = body.frame().await {
            let Ok(frame) = frame else {
                return false;
            };
            let length = frame.data_ref().map_or(0, Bytes::len);
            match left.checked_sub(length) {
                Some(less) => left = less,
                None => return false,
            }
        }
        true
    };
    match deadline {
        Some(deadline) => tokio::time::timeout_at(deadline, read)
            .await
            .unwrap_or(false),
        None => read.await,
    }
}

/// Says that the connection closes, when the body did not end. A client that
/// reads this does not send its next request on it.
pub(super) fn close_unless(ended: bool, version: Version, response: &mut Response) {
    // HTTP/2 has no such header: it ends one stream, not the connection.
    if !ended && version <= Version::HTTP_11 {
        response
            .headers_mut()
            .insert(CONNECTION, HeaderValue::from_static("close"));
    }
}

/// The body of a request after its holder dropped it, and whether it was read.
type Slot = Arc<Mutex<Option<(Body, bool)>>>;

/// A body that comes back when the one who holds it drops it. The extractors
/// of axum take the body and drop it when it is too large.
struct Lent {
    body: Body,
    read: bool,
    back: Slot,
}

impl HttpBody for Lent {
    type Data = Bytes;
    type Error = axum::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, axum::Error>>> {
        self.read = true;
        Pin::new(&mut self.body).poll_frame(context)
    }

    fn is_end_stream(&self) -> bool {
        self.body.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        self.body.size_hint()
    }
}

impl Drop for Lent {
    fn drop(&mut self) {
        let body = std::mem::take(&mut self.body);
        *self.back.lock().unwrap_or_else(PoisonError::into_inner) = Some((body, self.read));
    }
}

/// What is left to do with a lent body after the answer is there.
pub(super) struct Loan {
    back: Slot,
    asks_first: bool,
}

/// Gives `body` to a handler and keeps a way to get it back. A request
/// without a body needs none.
pub(super) fn lend(parts: &Parts, body: Body) -> (Body, Option<Loan>) {
    if body.is_end_stream() {
        return (body, None);
    }
    let back = Slot::default();
    let loan = Loan {
        back: Arc::clone(&back),
        asks_first: asks_first(parts.version, &parts.headers),
    };
    let lent = Lent {
        body,
        read: false,
        back,
    };
    (Body::new(lent), Some(loan))
}

impl Loan {
    /// Reads the rest of the body of a request that got 413. Gives `false`
    /// when the body did not end, or the handler still holds it.
    pub(super) async fn rest(self, limit: usize, deadline: Option<Instant>) -> bool {
        let slot = self
            .back
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        match slot {
            // Nothing of it is read, so no `100 Continue` went out.
            Some((body, false)) if self.asks_first => body.is_end_stream(),
            Some((mut body, _)) => rest(&mut body, limit, deadline).await,
            None => false,
        }
    }
}
