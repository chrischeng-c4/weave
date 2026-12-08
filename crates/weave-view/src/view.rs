//! The view tree.

use std::borrow::Cow;

use crate::event::Event;
use crate::into_view::{IntoAttr, IntoView};
use crate::island::Island;

/// A function that gives the current text of a reactive node.
///
/// On the server a page is built in an `async fn`, so the function must be `Send`.
#[cfg(not(target_arch = "wasm32"))]
pub type TextFn = Box<dyn Fn() -> String + Send>;
/// A function that gives the current text of a reactive node.
#[cfg(target_arch = "wasm32")]
pub type TextFn = Box<dyn Fn() -> String>;

/// One node of the tree that a page or a component returns.
pub enum View {
    /// Nothing.
    Empty,
    /// Text. The renderer escapes it.
    Text(Cow<'static, str>),
    /// Text that changes when a signal changes.
    Dynamic(TextFn),
    /// An HTML element.
    Element(Element),
    /// Nodes without a parent element.
    Fragment(Vec<View>),
    /// A component that also runs in the browser.
    Island(Island),
    /// Nodes for the `<head>` of the document. [`crate::Head`] makes it.
    Head(Vec<View>),
}

/// The value of an attribute.
pub enum AttrValue {
    /// A fixed value. The renderer escapes it.
    Text(Cow<'static, str>),
    /// `true` writes the bare attribute name; `false` writes nothing.
    Flag(bool),
    /// A value that changes when a signal changes.
    Dynamic(TextFn),
}

#[cfg(target_arch = "wasm32")]
pub(crate) type Listener = Box<dyn FnMut(Event)>;

/// An HTML element: a tag, attributes, event listeners and children.
pub struct Element {
    pub(crate) tag: Cow<'static, str>,
    pub(crate) attrs: Vec<(Cow<'static, str>, AttrValue)>,
    pub(crate) children: Vec<View>,
    #[cfg(target_arch = "wasm32")]
    pub(crate) listeners: Vec<(Cow<'static, str>, Listener)>,
}

/// Starts an element. The `view!` macro expands to calls of this function.
pub fn el(tag: impl Into<Cow<'static, str>>) -> Element {
    Element {
        tag: tag.into(),
        attrs: Vec::new(),
        children: Vec::new(),
        #[cfg(target_arch = "wasm32")]
        listeners: Vec::new(),
    }
}

impl Element {
    /// Adds an attribute.
    #[must_use]
    pub fn attr(mut self, name: impl Into<Cow<'static, str>>, value: impl IntoAttr) -> Self {
        self.attrs.push((name.into(), value.into_attr()));
        self
    }

    /// Adds a child.
    #[must_use]
    pub fn child(mut self, child: impl IntoView) -> Self {
        self.children.push(child.into_view());
        self
    }

    /// Adds an event listener, for example `on("click", …)`.
    ///
    /// Listeners exist only in the browser. The server drops the handler.
    #[must_use]
    #[cfg(target_arch = "wasm32")]
    pub fn on(
        mut self,
        event: impl Into<Cow<'static, str>>,
        handler: impl FnMut(Event) + 'static,
    ) -> Self {
        self.listeners.push((event.into(), Box::new(handler)));
        self
    }

    /// Adds an event listener, for example `on("click", …)`.
    ///
    /// Listeners exist only in the browser. The server drops the handler.
    #[must_use]
    #[cfg(not(target_arch = "wasm32"))]
    pub fn on(
        self,
        event: impl Into<Cow<'static, str>>,
        handler: impl FnMut(Event) + 'static,
    ) -> Self {
        let _ = (event.into(), handler);
        self
    }
}

impl From<Element> for View {
    fn from(element: Element) -> Self {
        View::Element(element)
    }
}
