//! The boundaries of a page: their first poll, and the body of a page that
//! streams (ADR 0018).

use std::collections::{BTreeMap, HashSet};
use std::convert::Infallible;
use std::future::{Future, poll_fn};
use std::hash::{BuildHasher, RandomState};
use std::panic::AssertUnwindSafe;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock};
use std::task::Poll;

use axum::body::{Body, Bytes};
use futures_util::future::join_all;
use futures_util::stream::{self, FuturesUnordered};
use futures_util::{FutureExt, StreamExt};
use tokio::sync::mpsc;
use tokio::task::JoinSet;
use tokio::time::Instant;
use weave_view::{Boundary, ContentFuture, View, content_of};

use crate::asset_url::Scope;
use crate::document::{Document, NO_SCRIPT_STYLE, PART_SCRIPT};
use crate::security::{Inline, Security};

/// Adds the time limit of the request to a future, and turns a panic into an
/// error.
fn guard(future: ContentFuture, deadline: Option<Instant>) -> ContentFuture {
    // The future is dropped inside, also after a timeout, so a panic of its
    // drop is caught too.
    let done = AssertUnwindSafe(async move {
        match deadline {
            Some(deadline) => tokio::time::timeout_at(deadline, future).await,
            None => Ok(future.await),
        }
    })
    .catch_unwind();
    Box::pin(async move {
        match done.await {
            Ok(Ok(outcome)) => outcome,
            Ok(Err(_)) => Err("it did not finish in time".to_owned()),
            Err(_) => Err("it panicked".to_owned()),
        }
    })
}

pub(super) fn report(messages: &[String], path: &str) {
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

pub(super) fn report_misplaced(count: usize, path: &str) {
    if count > 0 {
        eprintln!(
            "weave: {path}: `data-weave-shell` does nothing on a second `<main>`, in an island \
             and in a `<Suspense>`"
        );
    }
}

/// Polls the future of each boundary one time, and also the ones in content
/// that is ready. With `wait`, it waits for all of them. They run at the same
/// time. Gives the messages of the parts that failed.
pub(super) fn settle<'a>(
    view: &'a mut View,
    wait: bool,
    deadline: Option<Instant>,
    path: &'a str,
) -> Pin<Box<dyn Future<Output = Vec<String>> + Send + 'a>> {
    let nodes = weave_view::boundaries(view);
    // A `&mut View` is `Send`, so each node can be in a future of its own.
    let each = nodes.into_iter().map(move |node| async move {
        let mut failed = Vec::new();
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
                let messages = node.resolve(outcome);
                report(&messages, path);
                failed.extend(parts_that_failed(messages));
            }
        }
        if let Some(content) = node.content_mut() {
            failed.extend(settle(content, wait, deadline, path).await);
        }
        failed
    });
    Box::pin(join_all(each).map(|failed| failed.concat()))
}

/// The messages that say that a part failed.
pub(super) fn parts_that_failed(messages: Vec<String>) -> impl Iterator<Item = String> {
    messages
        .into_iter()
        .filter(|message| message.starts_with(weave_view::PART_FAILED))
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

/// The text for an attribute value between `"`.
fn attribute(text: &str) -> String {
    text.replace('&', "&amp;").replace('"', "&quot;")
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
    /// The ids of the component styles that the answer has.
    sent: HashSet<&'static str>,
    /// The inline texts that the policy of the page allows.
    allowed: HashSet<String>,
    /// Set when the policy of weave is on the response.
    security: Option<Arc<Security>>,
    path: String,
    /// What `asset` of a later part gives.
    assets: Option<Scope>,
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
            sent: document.sheets.iter().copied().collect(),
            allowed: document
                .scripts
                .iter()
                .chain(&document.styles)
                .cloned()
                .collect(),
            security: None,
            path: path.to_owned(),
            assets: None,
        }
    }

    /// The time limit, the style of the boundaries and the assets of later parts.
    pub(super) fn limits(mut self, deadline: Option<Instant>, bare: bool, assets: Scope) -> Self {
        self.deadline = deadline;
        self.bare = bare;
        self.assets = Some(assets);
        self
    }

    /// The body: the page up to `end`, where `</body>` is, then each part when
    /// it is ready, then the rest.
    ///
    /// The boundaries run in a task of their own, so a client that does not
    /// read does not stop them. Dropping the body stops the task.
    pub(super) fn body(
        mut self,
        mut html: String,
        end: usize,
        security: Option<Arc<Security>>,
    ) -> Body {
        self.security = security;
        let mut tail = html.split_off(end);
        tail.insert_str(
            0,
            &format!("<noscript><style>{NO_SCRIPT_STYLE}</style></noscript>"),
        );
        let (sender, receiver) = mpsc::unbounded_channel();
        // A `JoinSet` stops its task when it is dropped.
        let mut work = JoinSet::new();
        work.spawn(async move {
            while let Some(finished) = self.running.next().await {
                if sender.send(self.part(finished).await).is_err() {
                    break;
                }
            }
        });
        let parts = stream::unfold((receiver, work), |(mut receiver, work)| async move {
            let part = receiver.recv().await?;
            Some((part, (receiver, work)))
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
        let render = || weave_view::render_part(view, error, bare, ids);
        let streamed = match &self.assets {
            Some(assets) => assets.render(render),
            None => render(),
        };
        report(&streamed.messages, &self.path);
        report_dropped(streamed.dropped, &self.path);
        report_misplaced(streamed.shell.misplaced, &self.path);
        self.report_blocked(&streamed.rendered);
        self.running.extend(streamed.waiting.into_iter().map(run));
        let loader = self
            .loader
            .as_ref()
            .filter(|_| streamed.rendered.islands > 0)
            .map(|code| format!(" data-weave-loader=\"{}\"", attribute(code)))
            .unwrap_or_default();
        let new: BTreeMap<_, _> = streamed
            .rendered
            .sheets
            .iter()
            .filter(|sheet| self.sent.insert(sheet.id()))
            .map(|sheet| (sheet.id(), sheet.css()))
            .collect();
        let styles = (!new.is_empty())
            .then(|| serde_json::to_string(&new).ok())
            .flatten()
            .map(|json| format!(" data-weave-css=\"{}\"", attribute(&json)))
            .unwrap_or_default();
        format!(
            "<weave-part hidden data-weave-id=\"{id}\"{loader}{styles}>{}</weave-part><script>{PART_SCRIPT}</script>",
            streamed.rendered.html
        )
    }

    /// The policy was sent before this part existed.
    fn report_blocked(&self, rendered: &weave_view::Rendered) {
        let Some(security) = &self.security else {
            return;
        };
        for (texts, directive, tag) in [
            (&rendered.scripts, "script-src-elem", "script"),
            (&rendered.styles, "style-src-elem", "style"),
        ] {
            let worst = texts
                .iter()
                .filter(|text| !self.allowed.contains(*text))
                .map(|text| security.inline(directive, text))
                .max();
            let verb = match worst {
                Some(Inline::Blocked) => "blocks",
                Some(Inline::Unsure) => "can block",
                Some(Inline::Allowed) | None => continue,
            };
            eprintln!(
                "weave: {}: the content security policy {verb} an inline <{tag}> of a late part",
                self.path
            );
        }
    }
}
