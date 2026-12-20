//! The browser side: true hydration and DOM reconciliation.
//!
//! This module compiles only for `wasm32`. The native tests do not run it.

mod build;
mod hydration;
mod keyed;
mod show;

use std::cell::RefCell;
use std::rc::Rc;

use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use weave_reactive::Scope;
use web_sys::{CharacterData, Document, EventTarget, Node};

use crate::island::IslandEntry;
use crate::view::View;
use build::build_before;
use hydration::{HydrationMismatch, try_hydrate_roots};

type Callback = Closure<dyn FnMut(web_sys::Event)>;
type Listeners = Vec<(EventTarget, String, Callback)>;
type DeferredHook = Box<dyn FnOnce()>;

/// What one mount or hydration pass collected outside the reactive runtime:
/// event listeners and deferred `on:mount` hooks.
struct Mount {
    document: Document,
    listeners: Listeners,
    hooks: Vec<DeferredHook>,
}

impl Mount {
    fn new(document: Document) -> Self {
        Self {
            document,
            listeners: Vec::new(),
            hooks: Vec::new(),
        }
    }

    /// Runs the deferred mount hooks in document order.
    fn run_hooks(&mut self) {
        for hook in std::mem::take(&mut self.hooks) {
            hook();
        }
    }
}

/// Owned resources of one reactive branch (`Show`) or keyed item (`For`).
///
/// The first and the last of `nodes` stay the same for the life of the branch.
/// A `<Show>` or `<For>` inside it can change the nodes between them.
struct BranchMount {
    scope: Option<Scope>,
    listeners: Listeners,
    nodes: Vec<Node>,
}

type SharedBranch = Rc<RefCell<Option<BranchMount>>>;

impl BranchMount {
    fn new(scope: Scope, listeners: Listeners, nodes: Vec<Node>) -> Self {
        Self {
            scope: Some(scope),
            listeners,
            nodes,
        }
    }

    /// The nodes of the branch as they are now: from the first to the last one.
    fn live_nodes(&self) -> Vec<Node> {
        let (Some(first), Some(last)) = (self.nodes.first(), self.nodes.last()) else {
            return Vec::new();
        };
        let mut found = Vec::new();
        let mut next = Some(first.clone());
        while let Some(node) = next {
            next = node.next_sibling();
            let end = node == *last;
            found.push(node);
            if end {
                return found;
            }
        }
        // Somebody else took the nodes apart.
        self.nodes.clone()
    }

    /// Moves the nodes out of the page into one fragment, where they stay
    /// siblings: a `<For>` in them goes on working.
    fn hide(&self, document: &Document) {
        let fragment = document.create_document_fragment();
        for node in self.live_nodes() {
            let _ = fragment.append_child(&node);
        }
    }

    fn detach_nodes(&self) {
        for node in self.live_nodes() {
            if let Some(parent) = node.parent_node() {
                let _ = parent.remove_child(&node);
            }
        }
    }

    fn dispose(mut self) {
        if let Some(scope) = self.scope.take() {
            scope.dispose();
        }
        release_listeners(std::mem::take(&mut self.listeners));
        self.detach_nodes();
    }
}

fn dispose_shared_branch(branch: &SharedBranch) {
    let taken = branch.borrow_mut().take();
    if let Some(mounted) = taken {
        mounted.dispose();
    }
}

fn push_scoped_hooks(
    parent_hooks: &mut Vec<DeferredHook>,
    branch: &SharedBranch,
    hooks: Vec<DeferredHook>,
) {
    if hooks.is_empty() {
        return;
    }
    let branch = Rc::clone(branch);
    parent_hooks.push(Box::new(move || {
        let scope = branch.borrow_mut().as_mut().and_then(|b| b.scope.take());
        let Some(scope) = scope else {
            return;
        };
        scope.with(|| {
            for hook in hooks {
                hook();
            }
        });
        let mut slot = branch.borrow_mut();
        if let Some(mounted) = slot.as_mut() {
            mounted.scope = Some(scope);
        } else {
            drop(slot);
            scope.dispose();
        }
    }));
}

fn release_listeners(listeners: Listeners) {
    for (target, name, callback) in &listeners {
        let _ = target.remove_event_listener_with_callback(name, callback.as_ref().unchecked_ref());
    }
    free_later(listeners);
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
        release_listeners(inner.listeners);
        for node in &inner.roots {
            if let Some(parent) = node.parent_node() {
                let _ = parent.remove_child(node);
            }
        }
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
    build_before(view, parent, None, &mut mount, Ns::Html);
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
    let prev_last = parent.last_child();
    let mut mount = Mount::new(document);
    build_before(view, parent, None, &mut mount, Ns::Html);
    let roots = collect_nodes_between(parent, prev_last.as_ref(), None);
    mount.run_hooks();
    (roots, mount.listeners)
}

/// Finds each `weave-island` element of the page and hydrates its island.
///
/// Existing server-rendered DOM nodes inside `<weave-island>` are preserved in
/// place; event listeners, reactive effects and `on:mount` hooks attach directly
/// to them. If the server HTML is absent or does not match the view tree, falls
/// back to fresh DOM creation.
///
/// An element with a name or props that this app does not know stays as it is.
/// An island stays for the life of the page, until an enhanced form replaces
/// the region around it. The form script fires `weave:before-swap` on the old
/// region, and the islands there are unmounted. It fires `weave:after-swap` on
/// the new one, and the islands there are mounted. Use
/// [`mount_islands_with_handles`] to unmount the islands yourself.
pub fn mount_islands(entries: &[IslandEntry]) {
    let Some(document) = document() else {
        return;
    };
    let entries: Vec<IslandEntry> = entries
        .iter()
        .map(|entry| IslandEntry {
            name: entry.name,
            build: entry.build,
        })
        .collect();
    let found = document.query_selector_all("weave-island");
    let live = Rc::new(RefCell::new(mount_found(&entries, &document, found)));

    let old = Rc::clone(&live);
    on_region(&document, "weave:before-swap", move |region| {
        let (gone, kept): (Vec<_>, Vec<_>) = old
            .take()
            .into_iter()
            .partition(|(element, _)| region.contains(Some(element)));
        old.replace(kept);
        // The borrow is over, so a cleanup can do anything.
        for (_, mounted) in gone {
            mounted.unmount();
        }
    });
    let owner = document.clone();
    on_region(&document, "weave:after-swap", move |region| {
        let found = region.query_selector_all("weave-island");
        let mounted = mount_found(&entries, &owner, found);
        live.borrow_mut().extend(mounted);
    });
}

/// Calls `handle` with the target of each event `name`, for the life of the page.
fn on_region(document: &Document, name: &str, mut handle: impl FnMut(web_sys::Element) + 'static) {
    let callback = Callback::new(move |event: web_sys::Event| {
        if let Some(region) = event
            .target()
            .and_then(|target| target.dyn_into::<web_sys::Element>().ok())
        {
            handle(region);
        }
    });
    let _ = document.add_event_listener_with_callback(name, callback.as_ref().unchecked_ref());
    callback.forget();
}

/// Like [`mount_islands`], and gives one handle for each island that it mounted.
/// A form swap does not unmount or mount these islands.
pub fn mount_islands_with_handles(entries: &[IslandEntry]) -> Vec<Mounted> {
    let Some(document) = document() else {
        return Vec::new();
    };
    let found = document.query_selector_all("weave-island");
    mount_found(entries, &document, found)
        .into_iter()
        .map(|(_, mounted)| mounted)
        .collect()
}

/// Mounts the island of each element, and gives each element with its handle.
fn mount_found(
    entries: &[IslandEntry],
    document: &Document,
    found: Result<web_sys::NodeList, wasm_bindgen::JsValue>,
) -> Vec<(web_sys::Element, Mounted)> {
    let mut handles = Vec::new();
    let Ok(elements) = found else {
        return handles;
    };
    for index in 0..elements.length() {
        let Some(element) = elements
            .item(index)
            .and_then(|node| node.dyn_into::<web_sys::Element>().ok())
        else {
            continue;
        };
        // The part of a streamed page is mounted after its script moved it.
        if !element.is_connected() || matches!(element.closest("weave-part"), Ok(Some(_))) {
            continue;
        }
        let name = element.get_attribute("data-name").unwrap_or_default();
        let props = element.get_attribute("data-props").unwrap_or_default();
        let Some(entry) = entries.iter().find(|entry| entry.name == name) else {
            continue;
        };

        // Empty `<weave-island>` (for example created dynamically in the browser):
        // build directly in one pass without invoking `entry.build` twice.
        if element.first_child().is_none() {
            let (built, scope) = weave_reactive::scope(|| {
                let view = (entry.build)(&props)?;
                Some(build_roots(view, &element, document.clone()))
            });
            match built {
                Some((roots, listeners)) => {
                    handles.push((element, Mounted::new(scope, roots, listeners)));
                }
                None => scope.dispose(),
            }
            continue;
        }

        // True hydration: walk existing server-rendered DOM nodes in place.
        let (hydrated, scope) = weave_reactive::scope(|| {
            let view = (entry.build)(&props)?;
            Some(try_hydrate_roots(view, &element, document.clone()))
        });
        match hydrated {
            Some(Ok((roots, listeners))) => {
                handles.push((element, Mounted::new(scope, roots, listeners)));
            }
            Some(Err(HydrationMismatch)) => {
                // Dispose partial effects/sub-scopes from the failed attempt,
                // then fall back cleanly to fresh DOM creation.
                scope.dispose();
                let (built, fallback_scope) = weave_reactive::scope(|| {
                    let view = (entry.build)(&props)?;
                    element.set_inner_html("");
                    Some(build_roots(view, &element, document.clone()))
                });
                match built {
                    Some((roots, listeners)) => {
                        handles.push((element, Mounted::new(fallback_scope, roots, listeners)));
                    }
                    None => fallback_scope.dispose(),
                }
            }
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

fn is_raw_or_rcdata(tag: &str) -> bool {
    tag.eq_ignore_ascii_case("textarea")
        || tag.eq_ignore_ascii_case("title")
        || tag.eq_ignore_ascii_case("script")
        || tag.eq_ignore_ascii_case("style")
}

fn collect_nodes_between(parent: &Node, after: Option<&Node>, until: Option<&Node>) -> Vec<Node> {
    let mut nodes = Vec::new();
    let mut cursor = match after {
        Some(prev) => prev.next_sibling(),
        None => parent.first_child(),
    };
    while let Some(node) = cursor {
        if until.is_some_and(|end| node == *end) {
            break;
        }
        cursor = node.next_sibling();
        nodes.push(node);
    }
    nodes
}

fn comment_data(node: &Node) -> Option<String> {
    if node.node_type() != Node::COMMENT_NODE {
        return None;
    }
    node.dyn_ref::<CharacterData>().map(CharacterData::data)
}
