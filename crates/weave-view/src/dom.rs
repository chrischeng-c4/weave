//! The browser side: a view tree to DOM nodes.
//!
//! This module compiles only for `wasm32`. The native tests do not run it.

use std::cell::RefCell;

use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use weave_reactive::Scope;
use web_sys::{Document, EventTarget, Node};

use crate::event::Event;
use crate::island::IslandEntry;
use crate::view::{AttrValue, DomElement, Element, MountHook, View};

type Callback = Closure<dyn FnMut(web_sys::Event)>;
type Listeners = Vec<(EventTarget, String, Callback)>;

/// What one mount made outside the reactive runtime: listeners and hooks.
struct Mount {
    document: Document,
    listeners: Listeners,
    hooks: Vec<(DomElement, MountHook)>,
}

impl Mount {
    fn new(document: Document) -> Self {
        Self {
            document,
            listeners: Vec::new(),
            hooks: Vec::new(),
        }
    }

    /// Runs the mount hooks, in the order of the elements in the document.
    fn run_hooks(&mut self) {
        for (node, hook) in std::mem::take(&mut self.hooks) {
            hook(node);
        }
    }
}

/// A view that was mounted with [`mount_owned`] or [`mount_islands_with_handles`].
///
/// It owns the reactive scope, the listeners and the nodes of the view.
/// Dropping this value does not unmount: the view stays until
/// [`Mounted::unmount`] is called.
pub struct Mounted {
    inner: RefCell<Option<Inner>>,
}

struct Inner {
    scope: Scope,
    listeners: Listeners,
    roots: Vec<Node>,
}

impl Mounted {
    fn new(scope: Scope, roots: Vec<Node>, listeners: Listeners) -> Self {
        Self {
            inner: RefCell::new(Some(Inner {
                scope,
                listeners,
                roots,
            })),
        }
    }

    /// Removes the view from the page. A second call does nothing.
    ///
    /// In this order: the effects stop, the cleanups run, the signals and
    /// effects are removed, the listeners are released, then the nodes leave
    /// the document. The cleanups run while the nodes are still in the
    /// document, and they can still read and write signals. A write there does
    /// not run an effect of this view.
    pub fn unmount(&self) {
        // Take first, so a cleanup that calls `unmount` again finds nothing.
        let Some(inner) = self.inner.borrow_mut().take() else {
            return;
        };
        inner.scope.dispose();
        for (target, name, callback) in &inner.listeners {
            let _ =
                target.remove_event_listener_with_callback(name, callback.as_ref().unchecked_ref());
        }
        for node in &inner.roots {
            if let Some(parent) = node.parent_node() {
                let _ = parent.remove_child(node);
            }
        }
        // The handler that called `unmount` may still be running, so the
        // closures are freed after it returned.
        free_later(inner.listeners);
    }
}

fn free_later(listeners: Listeners) {
    if listeners.is_empty() {
        return;
    }
    let Some(window) = web_sys::window() else {
        // No window: keep the closures, which is safe.
        for (_, _, callback) in listeners {
            callback.forget();
        }
        return;
    };
    let later = Closure::once_into_js(move || drop(listeners));
    let _ = window.set_timeout_with_callback(later.unchecked_ref());
}

/// Builds the DOM nodes of `view` and appends them to `parent`.
///
/// A reactive text or attribute gets one effect, so call this inside a
/// reactive scope. The view cannot be unmounted: its listeners stay for the
/// life of the page. Mount hooks run after the nodes are appended to `parent`.
pub fn mount(view: View, parent: &Node) {
    let Some(document) = document() else {
        return;
    };
    let mut mount = Mount::new(document);
    build(view, parent, &mut mount, Ns::Html);
    mount.run_hooks();
    for (_, _, callback) in std::mem::take(&mut mount.listeners) {
        callback.forget();
    }
}

/// Builds `view` in a new reactive scope and appends the nodes to `parent`.
///
/// Mount hooks run after the nodes are appended to `parent`, so `parent`
/// should be in the document. Use [`Mounted::unmount`] to remove the view.
pub fn mount_owned(view: View, parent: &Node) -> Mounted {
    let document = document();
    let ((roots, listeners), scope) = weave_reactive::scope(|| match document {
        Some(document) => build_roots(view, parent, document),
        None => (Vec::new(), Vec::new()),
    });
    Mounted::new(scope, roots, listeners)
}

/// Builds `view` and runs its hooks. Call it inside a scope.
/// Gives the nodes that were added to `parent`, and the listeners.
fn build_roots(view: View, parent: &Node, document: Document) -> (Vec<Node>, Listeners) {
    let before = parent.child_nodes().length();
    let mut mount = Mount::new(document);
    build(view, parent, &mut mount, Ns::Html);
    let children = parent.child_nodes();
    let roots = (before..children.length())
        .filter_map(|index| children.item(index))
        .collect();
    mount.run_hooks();
    (roots, mount.listeners)
}

/// Finds each `weave-island` element of the page and mounts its island.
///
/// The new nodes replace the HTML that the server rendered for the island.
/// An element with a name or props that this app does not know stays as it is.
/// The islands stay for the life of the page. Use
/// [`mount_islands_with_handles`] to be able to unmount them.
pub fn mount_islands(entries: &[IslandEntry]) {
    for mounted in mount_islands_with_handles(entries) {
        // The handle goes away and the island stays.
        std::mem::forget(mounted);
    }
}

/// Like [`mount_islands`], and gives one handle for each island that it mounted.
pub fn mount_islands_with_handles(entries: &[IslandEntry]) -> Vec<Mounted> {
    let mut handles = Vec::new();
    let Some(document) = document() else {
        return handles;
    };
    let Ok(elements) = document.query_selector_all("weave-island") else {
        return handles;
    };
    for index in 0..elements.length() {
        let Some(element) = elements
            .item(index)
            .and_then(|node| node.dyn_into::<web_sys::Element>().ok())
        else {
            continue;
        };
        // An island inside an island is mounted by its parent, which already
        // took this element out of the document.
        if !element.is_connected() {
            continue;
        }
        let name = element.get_attribute("data-name").unwrap_or_default();
        let props = element.get_attribute("data-props").unwrap_or_default();
        let Some(entry) = entries.iter().find(|entry| entry.name == name) else {
            continue;
        };
        let (built, scope) = weave_reactive::scope(|| {
            let view = (entry.build)(&props)?;
            element.set_inner_html("");
            Some(build_roots(view, &element, document.clone()))
        });
        match built {
            Some((roots, listeners)) => handles.push(Mounted::new(scope, roots, listeners)),
            None => scope.dispose(),
        }
    }
    handles
}

fn document() -> Option<Document> {
    web_sys::window()?.document()
}

const SVG_NS: &str = "http://www.w3.org/2000/svg";
const MATHML_NS: &str = "http://www.w3.org/1998/Math/MathML";

/// The namespace that the elements of a view get in the browser.
#[derive(Clone, Copy, PartialEq)]
enum Ns {
    Html,
    Svg,
    MathMl,
}

impl Ns {
    /// The namespace of an element with this tag, inside a parent of `self`.
    fn of(self, tag: &str) -> Self {
        match tag {
            "svg" => Ns::Svg,
            "math" => Ns::MathMl,
            _ => self,
        }
    }

    /// The namespace of the children of an element with this tag. HTML starts
    /// again inside `foreignObject`.
    fn children(self, tag: &str) -> Self {
        if self == Ns::Svg && tag == "foreignObject" {
            Ns::Html
        } else {
            self
        }
    }
}

fn build(view: View, parent: &Node, mount: &mut Mount, ns: Ns) {
    match view {
        View::Empty => {}
        View::Text(text) => {
            let _ = parent.append_child(&mount.document.create_text_node(&text));
        }
        View::Dynamic(text) => {
            let node = mount.document.create_text_node("");
            let _ = parent.append_child(&node);
            weave_reactive::effect(move || node.set_data(&text()));
        }
        View::Element(element) => build_element(element, parent, mount, ns),
        View::Fragment(children) => {
            for child in children {
                build(child, parent, mount, ns);
            }
        }
        View::Island(island) => build((island.body)(), parent, mount, ns),
        // The server writes the head. An island does not change it.
        View::Head(_) => {}
    }
}

fn build_element(element: Element, parent: &Node, mount: &mut Mount, ns: Ns) {
    let own = ns.of(&element.tag);
    let created = match own {
        Ns::Html => mount.document.create_element(&element.tag),
        Ns::Svg => mount.document.create_element_ns(Some(SVG_NS), &element.tag),
        Ns::MathMl => mount
            .document
            .create_element_ns(Some(MATHML_NS), &element.tag),
    };
    let Ok(node) = created else {
        return;
    };
    let inner = own.children(&element.tag);
    for (name, value) in element.attrs {
        match value {
            AttrValue::Flag(false) => {}
            AttrValue::Flag(true) => {
                let _ = node.set_attribute(&name, "");
            }
            AttrValue::Text(text) => {
                let _ = node.set_attribute(&name, &text);
            }
            AttrValue::DynamicFlag(flag) => {
                let node = node.clone();
                weave_reactive::effect(move || {
                    if flag() {
                        let _ = node.set_attribute(&name, "");
                    } else {
                        let _ = node.remove_attribute(&name);
                    }
                });
            }
            AttrValue::Dynamic(text) => {
                let node = node.clone();
                weave_reactive::effect(move || {
                    let _ = node.set_attribute(&name, &text());
                });
            }
        }
    }
    for (name, mut handler) in element.listeners {
        let callback = Closure::<dyn FnMut(web_sys::Event)>::new(move |event: web_sys::Event| {
            handler(Event::new(event));
        });
        let _ = node.add_event_listener_with_callback(&name, callback.as_ref().unchecked_ref());
        mount
            .listeners
            .push((node.clone().unchecked_into(), name.into_owned(), callback));
    }
    // The hooks run after the whole tree is in the document. A parent comes
    // before its children.
    for hook in element.mount_hooks {
        mount.hooks.push((node.clone(), hook));
    }
    for child in element.children {
        build(child, &node, mount, inner);
    }
    let _ = parent.append_child(&node);
}
