//! The boundaries of a page: their first poll, and the body of a page that
//! streams (ADR 0018).

use std::collections::HashSet;
use std::convert::Infallible;
use std::future::{Future, poll_fn};
use std::hash::{BuildHasher, RandomState};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock};
use std::task::Poll;

use axum::body::{Body, Bytes};
use futures_util::future::join_all;
use futures_util::stream::{self, FuturesUnordered};
use futures_util::{FutureExt, StreamExt};
use tokio::time::Instant;
use weave_view::{Boundary, ContentFuture, View, content_of};

use crate::document::{Document, NO_SCRIPT_STYLE, PART_SCRIPT};
use crate::security::Security;

/// Adds the time limit of the request to a future, and turns a panic into an
/// error.
fn guard(future: ContentFuture, deadline: Option<Instant>) -> ContentFuture {
    let future = AssertUnwindSafe(future).catch_unwind();
    Box::pin(async move {
        let done = match deadline {
            Some(deadline) => tokio::time::timeout_at(deadline, future).await,
            None => Ok(future.await),
        };
        match done {
            Ok(Ok(outcome)) => outcome,
            Ok(Err(_)) => Err("it panicked".to_owned()),
            Err(_) => Err("it did not finish in time".to_owned()),
        }
    })
}

fn report(messages: &[String], path: &str) {
    for message in messages {
        eprintln!("weave: {path}: {message}");
    }
}

pub(super) fn report_dropped(count: usize, path: &str) {
    if count > 0 {
        let message = "weave: {path}: `<Suspense>` in an island, in `<head>` or in an element with \
                       text content shows only its fallback";
        eprintln!("{}", message.replace("{path}", path));
    }
}

/// Polls the future of each boundary one time, and also the ones in content
/// that is ready. With `wait`, it waits for all of them. They run at the same
/// time.
pub(super) fn settle<'a>(
    view: &'a mut View,
    wait: bool,
    deadline: Option<Instant>,
    path: &'a str,
) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>> {
    let nodes = weave_view::boundaries(view);
    // A `&mut View` is `Send`, so each node can be in a future of its own.
    let each = nodes.into_iter().map(move |node| async move {
        if let Some(future) = node.future_mut() {
            let inner = std::mem::replace(future, Box::pin(std::future::pending()));
            *future = guard(inner, deadline);
            let outcome = if wait {
                Some(future.await)
            } else {
                poll_fn(|context| {
                    Poll::Ready(match future.as_mut().poll(context) {
                        Poll::Ready(outcome) => Some(outcome),
                        Poll::Pending => None,
                    })
                })
                .await
            };
            if let Some(outcome) = outcome {
                report(&node.resolve(outcome), path);
            }
        }
        if let Some(content) = node.content_mut() {
            settle(content, wait, deadline, path).await;
        }
    });
    Box::pin(join_all(each).map(drop))
}

/// Makes the IDs of the boundaries of one answer. They differ from the ones of
/// another answer, so a late part of an old page cannot fill a boundary of a
/// new one.
pub(super) fn ids() -> impl FnMut() -> String + Send + 'static {
    static SEED: LazyLock<RandomState> = LazyLock::new(RandomState::new);
    static ANSWER: AtomicU64 = AtomicU64::new(0);
    let answer = SEED.hash_one(ANSWER.fetch_add(1, Ordering::Relaxed));
    let mut next = 0_usize;
    move || {
        next += 1;
        format!("{answer:x}-{next}")
    }
}

type Running = Pin<Box<dyn Future<Output = Finished> + Send>>;

struct Finished {
    id: String,
    error: Option<Box<View>>,
    outcome: Result<View, String>,
}

fn run(boundary: Boundary) -> Running {
    let Boundary { id, future, error } = boundary;
    Box::pin(future.map(move |outcome| Finished { id, error, outcome }))
}

/// What the body of a page that streams holds.
pub(super) struct Parts {
    running: FuturesUnordered<Running>,
    ids: Box<dyn FnMut() -> String + Send>,
    deadline: Option<Instant>,
    /// Islands and boundaries have no `style` attribute.
    bare: bool,
    /// The loader of the islands, when the first part of the page lacks it.
    loader: Option<String>,
    /// The inline texts that the policy of the page allows.
    allowed: HashSet<String>,
    /// Set when the policy of weave is on the response.
    security: Option<Arc<Security>>,
    path: String,
}

impl Parts {
    pub(super) fn new(
        waiting: Vec<Boundary>,
        ids: impl FnMut() -> String + Send + 'static,
        document: &Document,
        loader: Option<String>,
        path: &str,
    ) -> Self {
        Self {
            running: waiting.into_iter().map(run).collect(),
            ids: Box::new(ids),
            deadline: None,
            bare: false,
            loader,
            allowed: document
                .scripts
                .iter()
                .chain(&document.styles)
                .cloned()
                .collect(),
            security: None,
            path: path.to_owned(),
        }
    }

    /// The time limit and the style of the boundaries of later parts.
    pub(super) fn limits(mut self, deadline: Option<Instant>, bare: bool) -> Self {
        self.deadline = deadline;
        self.bare = bare;
        self
    }

    /// The body: the page up to `</body>`, then each part when it is ready,
    /// then the rest. Dropping it drops the futures.
    pub(super) fn body(mut self, mut html: String, security: Option<Arc<Security>>) -> Body {
        self.security = security;
        let mut tail = html.split_off(html.rfind("</body>").unwrap_or(html.len()));
        tail.insert_str(
            0,
            &format!("<noscript><style>{NO_SCRIPT_STYLE}</style></noscript>"),
        );
        let parts = stream::unfold(self, |mut parts| async move {
            let finished = parts.running.next().await?;
            let part = parts.part(finished).await;
            Some((part, parts))
        });
        let chunks = stream::once(std::future::ready(html))
            .chain(parts)
            .chain(stream::once(std::future::ready(tail)))
            // The compression polls the body again after its end.
            .fuse();
        Body::from_stream(chunks.map(|chunk| Ok::<_, Infallible>(Bytes::from(chunk))))
    }

    /// The HTML of one part, and its script.
    async fn part(&mut self, finished: Finished) -> String {
        let Finished {
            id,
            mut error,
            outcome,
        } = finished;
        let (mut view, messages) = content_of(&mut error, outcome);
        report(&messages, &self.path);
        settle(&mut view, false, self.deadline, &self.path).await;
        let (bare, ids) = (self.bare, &mut self.ids);
        let written = catch_unwind(AssertUnwindSafe(|| {
            weave_view::render_streamed(view, Vec::new(), bare, ids)
        }));
        let streamed = written.unwrap_or_else(|_| {
            let outcome = Err("it panicked while it was written".to_owned());
            let (view, messages) = content_of(&mut error, outcome);
            report(&messages, &self.path);
            weave_view::render_streamed(view, Vec::new(), bare, &mut self.ids)
        });
        report_dropped(streamed.dropped, &self.path);
        self.report_blocked(&streamed.rendered);
        self.running.extend(streamed.waiting.into_iter().map(run));
        let loader = self
            .loader
            .as_ref()
            .filter(|_| streamed.rendered.islands > 0)
            .map(|code| {
                let code = code.replace('&', "&amp;").replace('"', "&quot;");
                format!(" data-weave-loader=\"{code}\"")
            })
            .unwrap_or_default();
        format!(
            "<weave-part hidden data-weave-id=\"{id}\"{loader}>{}</weave-part><script>{PART_SCRIPT}</script>",
            streamed.rendered.html
        )
    }

    /// The policy was sent before this part existed.
    fn report_blocked(&self, rendered: &weave_view::Rendered) {
        let Some(security) = &self.security else {
            return;
        };
        for (texts, directive, tag) in [
            (&rendered.scripts, "script-src", "script"),
            (&rendered.styles, "style-src", "style"),
        ] {
            if texts.iter().any(|text| !self.allowed.contains(text))
                && security.blocks_inline(directive)
            {
                eprintln!(
                    "weave: {}: the content security policy blocks an inline <{tag}> of a late part",
                    self.path
                );
            }
        }
    }
}
