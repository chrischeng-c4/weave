//! [`Suspense`]: a part of a view that waits for data (ADR 0018).
//!
//! On the server the node holds the future of the content. In the browser
//! `Suspense` is its fallback: an island holds no boundary.

use std::fmt::Display;
use std::future::Future;
#[cfg(not(target_arch = "wasm32"))]
use std::pin::Pin;

#[cfg(not(target_arch = "wasm32"))]
use crate::head::take_head;
use crate::into_view::IntoView;
use crate::view::{Element, View};

/// The future of the content of a boundary. An error is the reason for the
/// log of the server.
#[cfg(not(target_arch = "wasm32"))]
#[doc(hidden)]
pub type ContentFuture = Pin<Box<dyn Future<Output = Result<View, String>> + Send>>;

/// The text of a failed boundary without an `error` view.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) const FAILED: &str = "This part could not be loaded.";

/// What the future of `content` gives: a view, or a `Result` of a view and an
/// error.
pub trait IntoContent {
    /// The view, or the reason of the failure.
    fn into_content(self) -> Result<View, String>;
}

impl<V: IntoView> IntoContent for V {
    fn into_content(self) -> Result<View, String> {
        Ok(self.into_view())
    }
}

impl<V: IntoView, E: Display> IntoContent for Result<V, E> {
    fn into_content(self) -> Result<View, String> {
        match self {
            Ok(view) => Ok(view.into_view()),
            Err(error) => Err(error.to_string()),
        }
    }
}

/// The `content` of [`Suspense`]: a future that gives the content.
pub struct SuspenseContent {
    #[cfg(not(target_arch = "wasm32"))]
    future: ContentFuture,
}

#[cfg(not(target_arch = "wasm32"))]
impl<F> From<F> for SuspenseContent
where
    F: Future + Send + 'static,
    F::Output: IntoContent,
{
    fn from(future: F) -> Self {
        Self {
            future: Box::pin(async move { future.await.into_content() }),
        }
    }
}

/// In the browser the content does not run.
#[cfg(target_arch = "wasm32")]
impl<F> From<F> for SuspenseContent
where
    F: Future + 'static,
    F::Output: IntoContent,
{
    fn from(future: F) -> Self {
        drop(future);
        Self {}
    }
}

/// The `fallback` or the `error` of [`Suspense`]: a view, an element or text.
#[derive(Default)]
pub struct SuspenseSlot(Option<View>);

impl From<View> for SuspenseSlot {
    fn from(view: View) -> Self {
        Self(Some(view))
    }
}

impl From<Element> for SuspenseSlot {
    fn from(element: Element) -> Self {
        Self(Some(View::Element(element)))
    }
}

impl From<&'static str> for SuspenseSlot {
    fn from(text: &'static str) -> Self {
        Self(Some(text.into_view()))
    }
}

impl From<String> for SuspenseSlot {
    fn from(text: String) -> Self {
        Self(Some(text.into_view()))
    }
}

/// The arguments of [`Suspense`].
pub struct SuspenseProps {
    /// What the page shows while the content loads.
    pub fallback: SuspenseSlot,
    /// The future of the content.
    pub content: SuspenseContent,
    /// What the page shows when the content fails. `view!` leaves it empty
    /// when the tag has no `error`.
    pub error: SuspenseSlot,
}

/// Shows `fallback` until the future `content` is ready.
///
/// The server sends the page with the fallback, then the content when it is
/// ready: see the README. Inside an island, inside another fallback, in
/// `<head>` and in an element whose content is text, it writes only the
/// fallback.
///
/// The status, the headers and the [`crate::Head`] items of the answer come
/// from the page function. A `Head` in the content is not written.
#[allow(non_snake_case)]
pub fn Suspense(props: SuspenseProps) -> View {
    let fallback = props.fallback.0.unwrap_or(View::Empty);
    #[cfg(not(target_arch = "wasm32"))]
    {
        View::Suspense(SuspenseView {
            state: State::Waiting {
                fallback: Box::new(fallback),
                future: props.content.future,
                error: props.error.0.map(Box::new),
            },
        })
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = (props.content, props.error);
        fallback
    }
}

/// The payload of [`View::Suspense`].
#[cfg(not(target_arch = "wasm32"))]
pub struct SuspenseView {
    pub(crate) state: State,
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) enum State {
    Waiting {
        fallback: Box<View>,
        future: ContentFuture,
        error: Option<Box<View>>,
    },
    Ready {
        content: Box<View>,
        /// The `error` view, when `content` is not it.
        error: Option<Box<View>>,
    },
}

#[cfg(not(target_arch = "wasm32"))]
impl SuspenseView {
    /// The future of a boundary that waits.
    #[doc(hidden)]
    pub fn future_mut(&mut self) -> Option<&mut ContentFuture> {
        match &mut self.state {
            State::Waiting { future, .. } => Some(future),
            State::Ready { .. } => None,
        }
    }

    /// The content of a boundary that is ready.
    #[doc(hidden)]
    pub fn content_mut(&mut self) -> Option<&mut View> {
        match &mut self.state {
            State::Waiting { .. } => None,
            State::Ready { content, .. } => Some(content),
        }
    }

    /// Puts the outcome of the future in its place. Gives the messages for the
    /// log of the server.
    #[doc(hidden)]
    pub fn resolve(&mut self, outcome: Result<View, String>) -> Vec<String> {
        let State::Waiting { error, .. } = &mut self.state else {
            return Vec::new();
        };
        let (content, messages) = content_of(error, outcome);
        self.state = State::Ready {
            content: Box::new(content),
            error: error.take(),
        };
        messages
    }
}

/// How the message of a part that failed starts.
#[cfg(not(target_arch = "wasm32"))]
#[doc(hidden)]
pub const PART_FAILED: &str = "a part failed: ";

/// The view of an outcome: the content, or the `error` view, which this takes.
/// A `Head` in it is removed. The messages are for the log of the server.
#[cfg(not(target_arch = "wasm32"))]
#[doc(hidden)]
pub fn content_of(
    error: &mut Option<Box<View>>,
    outcome: Result<View, String>,
) -> (View, Vec<String>) {
    let mut messages = Vec::new();
    let mut view = outcome.unwrap_or_else(|reason| {
        messages.push(format!("{PART_FAILED}{reason}"));
        error
            .take()
            .map_or_else(|| FAILED.into_view(), |view| *view)
    });
    if !take_head(&mut view).is_empty() {
        messages.push("a `Head` inside `<Suspense>` is not written".to_owned());
    }
    (view, messages)
}

/// Whether an element can hold no boundary: `<head>`, and the elements whose
/// content is text.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn holds_no_boundary(tag: &str) -> bool {
    ["head", "title", "textarea", "script", "style"]
        .iter()
        .any(|name| tag.eq_ignore_ascii_case(name))
}

/// The outermost boundaries of a view. It does not look inside an island, a
/// fallback, or an element that holds no boundary.
#[cfg(not(target_arch = "wasm32"))]
#[doc(hidden)]
pub fn boundaries(view: &mut View) -> Vec<&mut SuspenseView> {
    fn collect<'a>(view: &'a mut View, found: &mut Vec<&'a mut SuspenseView>) {
        match view {
            View::Element(element) if !holds_no_boundary(&element.tag) => {
                for child in &mut element.children {
                    collect(child, found);
                }
            }
            View::Fragment(children) => {
                for child in children {
                    collect(child, found);
                }
            }
            View::Show(show) => collect(&mut show.body, found),
            View::For(list) => {
                for (_, child) in &mut list.items {
                    collect(child, found);
                }
            }
            View::Suspense(node) => found.push(node),
            View::Element(_) | View::Empty | View::Text(_) | View::Dynamic(_) => {}
            View::Island(_) | View::Head(_) => {}
        }
    }
    let mut found = Vec::new();
    collect(view, &mut found);
    found
}
