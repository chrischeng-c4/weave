//! The view tree.

use std::borrow::Cow;

use crate::control::{ForView, ShowView};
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

/// A function that gives the current state of a reactive boolean attribute.
#[cfg(not(target_arch = "wasm32"))]
pub type FlagFn = Box<dyn Fn() -> bool + Send>;
/// A function that gives the current state of a reactive boolean attribute.
#[cfg(target_arch = "wasm32")]
pub type FlagFn = Box<dyn Fn() -> bool>;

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
    /// Reactive conditional rendering. [`crate::Show`] makes it.
    Show(ShowView),
    /// Keyed reactive list rendering. [`crate::For`] makes it.
    For(ForView),
    /// A part that waits for data. [`crate::Suspense`] makes it. In the
    /// browser there is no such node.
    #[cfg(not(target_arch = "wasm32"))]
    Suspense(crate::suspense::SuspenseView),
}

/// The value of an attribute.
pub enum AttrValue {
    /// A fixed value. The renderer escapes it.
    Text(Cow<'static, str>),
    /// `true` writes the bare attribute name; `false` writes nothing.
    Flag(bool),
    /// A value that changes when a signal changes.
    Dynamic(TextFn),
    /// Like [`AttrValue::Flag`], and it changes when a signal changes: the
    /// bare attribute is there while the function gives `true`.
    DynamicFlag(FlagFn),
}

impl AttrValue {
    /// For the attributes that need the text `true` or `false`: the value of
    /// a boolean becomes that text instead of a present or absent attribute.
    fn text_for(self, name: &str) -> Self {
        // Only a boolean changes. The check of the name makes a copy of it.
        if !matches!(self, AttrValue::Flag(_) | AttrValue::DynamicFlag(_)) || !wants_text(name) {
            return self;
        }
        match self {
            AttrValue::Flag(on) => {
                AttrValue::Text(Cow::Borrowed(if on { "true" } else { "false" }))
            }
            AttrValue::DynamicFlag(flag) => {
                AttrValue::Dynamic(Box::new(move || flag().to_string()))
            }
            other => other,
        }
    }
}

/// Whether an attribute holds the text `true` or `false`, and not a boolean
/// presence: `aria-*` and `data-*`, and the enumerated `contenteditable`,
/// `draggable` and `spellcheck`.
fn wants_text(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.starts_with("aria-")
        || name.starts_with("data-")
        || matches!(
            name.as_str(),
            "contenteditable" | "draggable" | "spellcheck"
        )
}

#[cfg(target_arch = "wasm32")]
pub(crate) type Listener = Box<dyn FnMut(Event)>;

/// The DOM node of an element, as [`Element::on_mount`] hands it over.
///
/// In the browser this is `web_sys::Element`. Use `JsCast::dyn_into` to reach
/// a type such as `HtmlCanvasElement`.
#[cfg(target_arch = "wasm32")]
pub type DomElement = web_sys::Element;

/// The DOM node of an element, as [`Element::on_mount`] hands it over.
///
/// On the server no node exists and the hook never runs. This type has no
/// value, so code that uses the node must compile only for `wasm32`.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug)]
pub struct DomElement(std::convert::Infallible);

#[cfg(target_arch = "wasm32")]
pub(crate) type MountHook = Box<dyn FnOnce(DomElement)>;

/// An HTML element: a tag, attributes, event listeners and children.
pub struct Element {
    pub(crate) tag: Cow<'static, str>,
    pub(crate) attrs: Vec<(Cow<'static, str>, AttrValue)>,
    pub(crate) children: Vec<View>,
    #[cfg(target_arch = "wasm32")]
    pub(crate) listeners: Vec<(Cow<'static, str>, Listener)>,
    #[cfg(target_arch = "wasm32")]
    pub(crate) mount_hooks: Vec<MountHook>,
}

/// Starts an element. The `view!` macro expands to calls of this function.
pub fn el(tag: impl Into<Cow<'static, str>>) -> Element {
    Element {
        tag: tag.into(),
        attrs: Vec::new(),
        children: Vec::new(),
        #[cfg(target_arch = "wasm32")]
        listeners: Vec::new(),
        #[cfg(target_arch = "wasm32")]
        mount_hooks: Vec::new(),
    }
}

impl Element {
    /// Adds an attribute.
    ///
    /// A `bool`, or a signal or closure of `bool`, is a boolean attribute:
    /// `true` writes the bare name and `false` writes nothing. The attributes
    /// `aria-*`, `data-*`, `contenteditable`, `draggable` and `spellcheck` are
    /// the exception. They get the text `true` or `false`.
    #[must_use]
    pub fn attr(mut self, name: impl Into<Cow<'static, str>>, value: impl IntoAttr) -> Self {
        let name = name.into();
        let value = value.into_attr().text_for(&name);
        self.attrs.push((name, value));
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

    /// Registers a function that receives the DOM node of this element.
    ///
    /// The function runs once in the browser, after the whole island is
    /// connected to the document, inside the reactive scope of the island. An
    /// effect or a cleanup that it makes belongs to the island. The server
    /// drops the function, and the HTML does not change.
    #[must_use]
    #[cfg(target_arch = "wasm32")]
    pub fn on_mount(mut self, hook: impl FnOnce(DomElement) + 'static) -> Self {
        self.mount_hooks.push(Box::new(hook));
        self
    }

    /// Registers a function that receives the DOM node of this element.
    ///
    /// The function runs once in the browser, after the whole island is
    /// connected to the document, inside the reactive scope of the island. An
    /// effect or a cleanup that it makes belongs to the island. The server
    /// drops the function, and the HTML does not change.
    #[must_use]
    #[cfg(not(target_arch = "wasm32"))]
    pub fn on_mount(self, hook: impl FnOnce(DomElement) + 'static) -> Self {
        let _ = hook;
        self
    }
}

impl From<Element> for View {
    fn from(element: Element) -> Self {
        View::Element(element)
    }
}
