//! The browser side: true hydration and DOM reconciliation.
//!
//! This module compiles only for `wasm32`. The native tests do not run it.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;

use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use weave_reactive::Scope;
use web_sys::{CharacterData, Document, EventTarget, Node};

use crate::control::{ForItem, ForView, ShowBranch, ShowView};
use crate::escape;
use crate::event::Event;
use crate::island::IslandEntry;
use crate::view::{AttrValue, Element, View};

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

    fn detach_nodes(&self) {
        for node in &self.nodes {
            if let Some(parent) = node.parent_node() {
                let _ = parent.remove_child(node);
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
        if !element.is_connected() {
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

// ---------------------------------------------------------------------------
// Hydration
// ---------------------------------------------------------------------------

struct HydrationMismatch;

/// Cursor walking existing child nodes of `parent` up to an optional exclusive
/// `end` boundary node.
struct Cursor {
    parent: Node,
    current: Option<Node>,
    end: Option<Node>,
    prev_was_text: bool,
    allow_markers: bool,
}

impl Cursor {
    fn is_at_end(&self) -> bool {
        match (&self.current, &self.end) {
            (None, _) => true,
            (Some(cur), Some(end)) => cur == end,
            _ => false,
        }
    }

    fn peek(&self) -> Option<&Node> {
        if self.is_at_end() {
            None
        } else {
            self.current.as_ref()
        }
    }

    fn next_node(&mut self) -> Option<Node> {
        if self.is_at_end() {
            return None;
        }
        let node = self.current.take()?;
        self.current = node.next_sibling();
        Some(node)
    }

    fn insert_before_current(&self, node: &Node) {
        let _ = self.parent.insert_before(node, self.current.as_ref());
    }
}

fn try_hydrate_roots(
    view: View,
    parent: &Node,
    document: Document,
) -> Result<(Vec<Node>, Listeners), HydrationMismatch> {
    let mut cursor = Cursor {
        parent: parent.clone(),
        current: parent.first_child(),
        end: None,
        prev_was_text: false,
        allow_markers: true,
    };
    let mut mount = Mount::new(document);
    let result = hydrate_view(view, &mut cursor, &mut mount, Ns::Html).and_then(|()| {
        if cursor.is_at_end() {
            Ok(())
        } else {
            Err(HydrationMismatch)
        }
    });
    if result.is_err() {
        // Detach any listeners attached before the mismatch; drop hooks unrun.
        release_listeners(mount.listeners);
        return Err(HydrationMismatch);
    }
    let roots = collect_nodes_between(parent, None, None);
    mount.run_hooks();
    Ok((roots, mount.listeners))
}

fn consume_text_separator(cursor: &mut Cursor) -> Result<(), HydrationMismatch> {
    if cursor.allow_markers && cursor.prev_was_text {
        let Some(node) = cursor.peek() else {
            return Err(HydrationMismatch);
        };
        if comment_data(node).as_deref() != Some("weave:t") {
            return Err(HydrationMismatch);
        }
        cursor.next_node();
    }
    Ok(())
}

fn find_matching_comment(
    cursor: &mut Cursor,
    is_open: impl Fn(&str) -> bool,
    close_exact: &str,
) -> Result<Node, HydrationMismatch> {
    let mut depth: usize = 0;
    while let Some(node) = cursor.next_node() {
        if let Some(data) = comment_data(&node) {
            if is_open(&data) {
                depth += 1;
            } else if data == close_exact {
                if depth == 0 {
                    return Ok(node);
                }
                depth -= 1;
            }
        }
    }
    Err(HydrationMismatch)
}

fn hydrate_view(
    view: View,
    cursor: &mut Cursor,
    mount: &mut Mount,
    ns: Ns,
) -> Result<(), HydrationMismatch> {
    match view {
        View::Empty | View::Head(_) => Ok(()),
        View::Text(text) => {
            consume_text_separator(cursor)?;
            cursor.prev_was_text = true;
            if text.is_empty() {
                return Ok(());
            }
            let Some(node) = cursor.peek() else {
                return Err(HydrationMismatch);
            };
            if node.node_type() != Node::TEXT_NODE {
                return Err(HydrationMismatch);
            }
            cursor.next_node();
            Ok(())
        }
        View::Dynamic(text) => {
            consume_text_separator(cursor)?;
            cursor.prev_was_text = true;
            let text_node = if let Some(existing) = cursor
                .peek()
                .filter(|node| node.node_type() == Node::TEXT_NODE)
                .and_then(|node| node.dyn_ref::<web_sys::Text>().cloned())
            {
                cursor.next_node();
                existing
            } else {
                // SSR produced an empty string, so the HTML parser created no Text node.
                let created = mount.document.create_text_node("");
                cursor.insert_before_current(&created);
                created
            };
            weave_reactive::effect(move || {
                let next = text();
                if text_node.data() != next {
                    text_node.set_data(&next);
                }
            });
            Ok(())
        }
        View::Element(element) => {
            cursor.prev_was_text = false;
            hydrate_element(element, cursor, mount, ns)?;
            cursor.prev_was_text = false;
            Ok(())
        }
        View::Fragment(children) => {
            for child in children {
                hydrate_view(child, cursor, mount, ns)?;
            }
            Ok(())
        }
        View::Island(island) => hydrate_view((island.body)(), cursor, mount, ns),
        View::Show(show) => {
            cursor.prev_was_text = false;
            hydrate_show(show, cursor, mount, ns)?;
            cursor.prev_was_text = false;
            Ok(())
        }
        View::For(list) => {
            cursor.prev_was_text = false;
            hydrate_for(list, cursor, mount, ns)?;
            cursor.prev_was_text = false;
            Ok(())
        }
    }
}

fn hydrate_element(
    element: Element,
    cursor: &mut Cursor,
    mount: &mut Mount,
    ns: Ns,
) -> Result<(), HydrationMismatch> {
    let Some(node) = cursor.peek() else {
        return Err(HydrationMismatch);
    };
    if node.node_type() != Node::ELEMENT_NODE {
        return Err(HydrationMismatch);
    }
    let Some(dom_el) = node.dyn_ref::<web_sys::Element>().cloned() else {
        return Err(HydrationMismatch);
    };
    if !dom_el.tag_name().eq_ignore_ascii_case(&element.tag) {
        return Err(HydrationMismatch);
    }
    cursor.next_node();

    // Attach reactive attribute effects in place; leave static attributes untouched.
    for (name, value) in element.attrs {
        match value {
            AttrValue::Flag(_) | AttrValue::Text(_) => {}
            AttrValue::DynamicFlag(flag) => {
                let el = dom_el.clone();
                weave_reactive::effect(move || {
                    if flag() {
                        if !el.has_attribute(&name) {
                            let _ = el.set_attribute(&name, "");
                        }
                    } else if el.has_attribute(&name) {
                        let _ = el.remove_attribute(&name);
                    }
                });
            }
            AttrValue::Dynamic(text) => {
                let el = dom_el.clone();
                weave_reactive::effect(move || {
                    let next = text();
                    if el.get_attribute(&name).as_deref() != Some(next.as_str()) {
                        let _ = el.set_attribute(&name, &next);
                    }
                });
            }
        }
    }

    attach_listeners(&dom_el, element.listeners, &mut mount.listeners);

    for hook in element.mount_hooks {
        let el = dom_el.clone();
        mount.hooks.push(Box::new(move || hook(el)));
    }

    if !element.children.is_empty() {
        let inner_ns = ns.of(&element.tag).children(&element.tag);
        let child_allow_markers = cursor.allow_markers && !is_raw_or_rcdata(&element.tag);
        let mut child_cursor = Cursor {
            parent: dom_el.clone().into(),
            current: dom_el.first_child(),
            end: None,
            prev_was_text: false,
            allow_markers: child_allow_markers,
        };
        for child in element.children {
            hydrate_view(child, &mut child_cursor, mount, inner_ns)?;
        }
        if !child_cursor.is_at_end() {
            return Err(HydrationMismatch);
        }
    }

    Ok(())
}

// ---------------------------------------------------------------------------
// Reactive Show (Hydration + Fresh Build + Branch Switching)
// ---------------------------------------------------------------------------

enum ShowBranchState {
    Factory {
        build: Rc<dyn Fn() -> View>,
        mounted: Option<SharedBranch>,
    },
    Static {
        view: Option<View>,
        mounted: Option<SharedBranch>,
    },
}

impl ShowBranchState {
    fn from_branch(branch: ShowBranch) -> Self {
        match branch {
            ShowBranch::Factory(build) => Self::Factory {
                build: Rc::from(build),
                mounted: None,
            },
            ShowBranch::Static(view) => Self::Static {
                view: Some(*view),
                mounted: None,
            },
        }
    }
}

struct ShowState {
    document: Document,
    ns: Ns,
    end_marker: Node,
    then_branch: ShowBranchState,
    fallback_branch: ShowBranchState,
    active: Option<bool>,
}

fn hydrate_show(
    show: ShowView,
    cursor: &mut Cursor,
    mount: &mut Mount,
    ns: Ns,
) -> Result<(), HydrationMismatch> {
    if !cursor.allow_markers {
        return Err(HydrationMismatch);
    }
    let Some(open_node) = cursor.peek() else {
        return Err(HydrationMismatch);
    };
    if comment_data(open_node).as_deref() != Some("weave:s") {
        return Err(HydrationMismatch);
    }
    let start_marker = cursor.next_node().ok_or(HydrationMismatch)?;
    let end_marker = find_matching_comment(cursor, |data| data == "weave:s", "/weave:s")?;

    let initial_cond = weave_reactive::untrack(|| (show.when)());
    let mut then_branch = ShowBranchState::from_branch(show.then);
    let mut fallback_branch = ShowBranchState::from_branch(show.fallback);

    let active_slot = if initial_cond {
        &mut then_branch
    } else {
        &mut fallback_branch
    };

    let ((hydrate_res, inner_listeners, inner_hooks), branch_scope) = weave_reactive::scope(|| {
        let initial_view = match active_slot {
            ShowBranchState::Factory { build, .. } => build(),
            ShowBranchState::Static { view, .. } => view.take().unwrap_or(View::Empty),
        };
        let mut inner_cursor = Cursor {
            parent: cursor.parent.clone(),
            current: start_marker.next_sibling(),
            end: Some(end_marker.clone()),
            prev_was_text: false,
            allow_markers: cursor.allow_markers,
        };
        let mut inner_mount = Mount::new(mount.document.clone());
        let res =
            hydrate_view(initial_view, &mut inner_cursor, &mut inner_mount, ns).and_then(|()| {
                if inner_cursor.is_at_end() {
                    Ok(())
                } else {
                    Err(HydrationMismatch)
                }
            });
        (res, inner_mount.listeners, inner_mount.hooks)
    });

    if hydrate_res.is_err() {
        branch_scope.dispose();
        release_listeners(inner_listeners);
        return Err(HydrationMismatch);
    }

    let nodes = collect_nodes_between(&cursor.parent, Some(&start_marker), Some(&end_marker));
    let branch_rc = Rc::new(RefCell::new(Some(BranchMount::new(
        branch_scope,
        inner_listeners,
        nodes,
    ))));
    push_scoped_hooks(&mut mount.hooks, &branch_rc, inner_hooks);

    match active_slot {
        ShowBranchState::Factory { mounted, .. } | ShowBranchState::Static { mounted, .. } => {
            *mounted = Some(branch_rc);
        }
    }

    let state = Rc::new(RefCell::new(ShowState {
        document: mount.document.clone(),
        ns,
        end_marker,
        then_branch,
        fallback_branch,
        active: Some(initial_cond),
    }));

    register_show_lifecycle(state, show.when);
    Ok(())
}

fn build_show_before(
    show: ShowView,
    parent: &Node,
    before: Option<&Node>,
    mount: &mut Mount,
    ns: Ns,
) {
    let start_marker: Node = mount.document.create_comment("weave:s").into();
    let end_marker: Node = mount.document.create_comment("/weave:s").into();
    let _ = parent.insert_before(&start_marker, before);
    let _ = parent.insert_before(&end_marker, before);

    let initial_cond = weave_reactive::untrack(|| (show.when)());
    let mut then_branch = ShowBranchState::from_branch(show.then);
    let mut fallback_branch = ShowBranchState::from_branch(show.fallback);

    let active_slot = if initial_cond {
        &mut then_branch
    } else {
        &mut fallback_branch
    };

    let ((nodes, inner_listeners, inner_hooks), branch_scope) = weave_reactive::scope(|| {
        let initial_view = match active_slot {
            ShowBranchState::Factory { build, .. } => build(),
            ShowBranchState::Static { view, .. } => view.take().unwrap_or(View::Empty),
        };
        build_before_with_nodes(
            initial_view,
            parent,
            Some(&end_marker),
            mount.document.clone(),
            ns,
        )
    });

    let branch_rc = Rc::new(RefCell::new(Some(BranchMount::new(
        branch_scope,
        inner_listeners,
        nodes,
    ))));
    push_scoped_hooks(&mut mount.hooks, &branch_rc, inner_hooks);

    match active_slot {
        ShowBranchState::Factory { mounted, .. } | ShowBranchState::Static { mounted, .. } => {
            *mounted = Some(branch_rc);
        }
    }

    let state = Rc::new(RefCell::new(ShowState {
        document: mount.document.clone(),
        ns,
        end_marker,
        then_branch,
        fallback_branch,
        active: Some(initial_cond),
    }));

    register_show_lifecycle(state, show.when);
}

fn register_show_lifecycle(state: Rc<RefCell<ShowState>>, when: Box<dyn Fn() -> bool>) {
    let cleanup_state = Rc::clone(&state);
    weave_reactive::on_cleanup(move || {
        let (then_mounted, fallback_mounted) = {
            let mut st = cleanup_state.borrow_mut();
            let then_m = match &mut st.then_branch {
                ShowBranchState::Factory { mounted, .. }
                | ShowBranchState::Static { mounted, .. } => mounted.take(),
            };
            let fall_m = match &mut st.fallback_branch {
                ShowBranchState::Factory { mounted, .. }
                | ShowBranchState::Static { mounted, .. } => mounted.take(),
            };
            (then_m, fall_m)
        };
        if let Some(branch) = then_mounted {
            dispose_shared_branch(&branch);
        }
        if let Some(branch) = fallback_mounted {
            dispose_shared_branch(&branch);
        }
    });

    weave_reactive::effect(move || {
        let next_cond = when();
        switch_show(&state, next_cond);
    });
}

enum NextShowAction {
    BuildFactory(Rc<dyn Fn() -> View>),
    BuildStatic(View),
    ReattachStatic(SharedBranch),
    Empty,
}

fn switch_show(state: &Rc<RefCell<ShowState>>, next_cond: bool) {
    let (to_dispose, action, document, ns, end_marker) = {
        let mut st = state.borrow_mut();
        if st.active == Some(next_cond) {
            return;
        }
        let prev_cond = st.active;
        st.active = Some(next_cond);

        let to_dispose = match prev_cond {
            Some(true) => match &mut st.then_branch {
                ShowBranchState::Factory { mounted, .. } => mounted.take(),
                ShowBranchState::Static { mounted, .. } => {
                    if let Some(branch) = mounted.as_ref()
                        && let Some(inner) = branch.borrow().as_ref()
                    {
                        inner.detach_nodes();
                    }
                    None
                }
            },
            Some(false) => match &mut st.fallback_branch {
                ShowBranchState::Factory { mounted, .. } => mounted.take(),
                ShowBranchState::Static { mounted, .. } => {
                    if let Some(branch) = mounted.as_ref()
                        && let Some(inner) = branch.borrow().as_ref()
                    {
                        inner.detach_nodes();
                    }
                    None
                }
            },
            None => None,
        };

        let target = if next_cond {
            &mut st.then_branch
        } else {
            &mut st.fallback_branch
        };
        let action = match target {
            ShowBranchState::Factory { build, .. } => {
                NextShowAction::BuildFactory(Rc::clone(build))
            }
            ShowBranchState::Static { view, mounted } => {
                if let Some(existing) = mounted.as_ref() {
                    NextShowAction::ReattachStatic(Rc::clone(existing))
                } else if let Some(view) = view.take() {
                    NextShowAction::BuildStatic(view)
                } else {
                    NextShowAction::Empty
                }
            }
        };

        (
            to_dispose,
            action,
            st.document.clone(),
            st.ns,
            st.end_marker.clone(),
        )
    };

    // Dispose old factory branch outside the `ShowState` borrow.
    if let Some(old_branch) = to_dispose {
        dispose_shared_branch(&old_branch);
    }

    let Some(parent) = end_marker.parent_node() else {
        return;
    };

    match action {
        NextShowAction::ReattachStatic(branch) => {
            if let Some(inner) = branch.borrow().as_ref() {
                for node in &inner.nodes {
                    let _ = parent.insert_before(node, Some(&end_marker));
                }
            }
        }
        NextShowAction::BuildFactory(build) => {
            let ((nodes, listeners), branch_scope) = weave_reactive::scope(|| {
                let view = build();
                let (nodes, listeners, hooks) =
                    build_before_with_nodes(view, &parent, Some(&end_marker), document, ns);
                for hook in hooks {
                    hook();
                }
                (nodes, listeners)
            });
            let branch_rc = Rc::new(RefCell::new(Some(BranchMount::new(
                branch_scope,
                listeners,
                nodes,
            ))));
            let mut st = state.borrow_mut();
            if st.active == Some(next_cond) {
                let target = if next_cond {
                    &mut st.then_branch
                } else {
                    &mut st.fallback_branch
                };
                if let ShowBranchState::Factory { mounted, .. } = target {
                    *mounted = Some(branch_rc);
                }
            } else {
                drop(st);
                dispose_shared_branch(&branch_rc);
            }
        }
        NextShowAction::BuildStatic(view) => {
            let ((nodes, listeners), branch_scope) = weave_reactive::scope(|| {
                let (nodes, listeners, hooks) =
                    build_before_with_nodes(view, &parent, Some(&end_marker), document, ns);
                for hook in hooks {
                    hook();
                }
                (nodes, listeners)
            });
            let branch_rc = Rc::new(RefCell::new(Some(BranchMount::new(
                branch_scope,
                listeners,
                nodes,
            ))));
            let mut st = state.borrow_mut();
            let active_matches = st.active == Some(next_cond);
            let target = if next_cond {
                &mut st.then_branch
            } else {
                &mut st.fallback_branch
            };
            if let ShowBranchState::Static { mounted, .. } = target {
                if !active_matches && let Some(inner) = branch_rc.borrow().as_ref() {
                    inner.detach_nodes();
                }
                *mounted = Some(branch_rc);
            }
        }
        NextShowAction::Empty => {}
    }
}

// ---------------------------------------------------------------------------
// Keyed Reactive For (Hydration + Fresh Build + In-Place Reconciliation)
// ---------------------------------------------------------------------------

struct KeyedEntry {
    key: String,
    mount: SharedBranch,
}

struct ForState {
    document: Document,
    ns: Ns,
    end_marker: Node,
    entries: Vec<KeyedEntry>,
}

fn dispose_entries(entries: Vec<KeyedEntry>) {
    for entry in entries {
        dispose_shared_branch(&entry.mount);
    }
}

fn hydrate_for(
    for_view: ForView,
    cursor: &mut Cursor,
    mount: &mut Mount,
    ns: Ns,
) -> Result<(), HydrationMismatch> {
    if !cursor.allow_markers {
        return Err(HydrationMismatch);
    }
    let Some(open_node) = cursor.peek() else {
        return Err(HydrationMismatch);
    };
    if comment_data(open_node).as_deref() != Some("weave:f") {
        return Err(HydrationMismatch);
    }
    let start_marker = cursor.next_node().ok_or(HydrationMismatch)?;
    let end_marker = find_matching_comment(cursor, |data| data == "weave:f", "/weave:f")?;

    let initial_items = weave_reactive::untrack(|| (for_view.each)());

    let mut list_cursor = Cursor {
        parent: cursor.parent.clone(),
        current: start_marker.next_sibling(),
        end: Some(end_marker.clone()),
        prev_was_text: false,
        allow_markers: cursor.allow_markers,
    };

    let mut entries: Vec<KeyedEntry> = Vec::with_capacity(initial_items.len());
    let mut pending_hooks: Vec<DeferredHook> = Vec::new();

    for ForItem { key, render } in initial_items {
        let expected_open = format!("weave:k:{}", escape::escape_comment_key(&key));
        let open_ok = list_cursor
            .peek()
            .and_then(comment_data)
            .is_some_and(|data| data == expected_open);
        if !open_ok {
            dispose_entries(entries);
            return Err(HydrationMismatch);
        }
        let Some(key_start) = list_cursor.next_node() else {
            dispose_entries(entries);
            return Err(HydrationMismatch);
        };
        let Ok(key_end) = find_matching_comment(
            &mut list_cursor,
            |data| data.starts_with("weave:k:"),
            "/weave:k",
        ) else {
            dispose_entries(entries);
            return Err(HydrationMismatch);
        };

        let ((hydrate_res, inner_listeners, inner_hooks), item_scope) =
            weave_reactive::scope(|| {
                let item_view = render();
                let mut item_cursor = Cursor {
                    parent: cursor.parent.clone(),
                    current: key_start.next_sibling(),
                    end: Some(key_end.clone()),
                    prev_was_text: false,
                    allow_markers: cursor.allow_markers,
                };
                let mut inner_mount = Mount::new(mount.document.clone());
                let res = hydrate_view(item_view, &mut item_cursor, &mut inner_mount, ns).and_then(
                    |()| {
                        if item_cursor.is_at_end() {
                            Ok(())
                        } else {
                            Err(HydrationMismatch)
                        }
                    },
                );
                (res, inner_mount.listeners, inner_mount.hooks)
            });

        if hydrate_res.is_err() {
            item_scope.dispose();
            release_listeners(inner_listeners);
            dispose_entries(entries);
            return Err(HydrationMismatch);
        }

        let mut nodes = Vec::new();
        nodes.push(key_start.clone());
        nodes.extend(collect_nodes_between(
            &cursor.parent,
            Some(&key_start),
            Some(&key_end),
        ));
        nodes.push(key_end);

        let branch_rc = Rc::new(RefCell::new(Some(BranchMount::new(
            item_scope,
            inner_listeners,
            nodes,
        ))));
        push_scoped_hooks(&mut pending_hooks, &branch_rc, inner_hooks);
        entries.push(KeyedEntry {
            key,
            mount: branch_rc,
        });
    }

    if !list_cursor.is_at_end() {
        dispose_entries(entries);
        return Err(HydrationMismatch);
    }

    mount.hooks.extend(pending_hooks);

    let state = Rc::new(RefCell::new(ForState {
        document: mount.document.clone(),
        ns,
        end_marker,
        entries,
    }));

    register_for_lifecycle(state, for_view.each);
    Ok(())
}

fn build_for_before(
    for_view: ForView,
    parent: &Node,
    before: Option<&Node>,
    mount: &mut Mount,
    ns: Ns,
) {
    let start_marker: Node = mount.document.create_comment("weave:f").into();
    let end_marker: Node = mount.document.create_comment("/weave:f").into();
    let _ = parent.insert_before(&start_marker, before);
    let _ = parent.insert_before(&end_marker, before);

    let initial_items = weave_reactive::untrack(|| (for_view.each)());
    let mut entries = Vec::with_capacity(initial_items.len());

    for ForItem { key, render } in initial_items {
        let ((nodes, inner_listeners, inner_hooks), item_scope) = weave_reactive::scope(|| {
            build_before_with_nodes(
                render(),
                parent,
                Some(&end_marker),
                mount.document.clone(),
                ns,
            )
        });
        let branch_rc = Rc::new(RefCell::new(Some(BranchMount::new(
            item_scope,
            inner_listeners,
            nodes,
        ))));
        push_scoped_hooks(&mut mount.hooks, &branch_rc, inner_hooks);
        entries.push(KeyedEntry {
            key,
            mount: branch_rc,
        });
    }

    let state = Rc::new(RefCell::new(ForState {
        document: mount.document.clone(),
        ns,
        end_marker,
        entries,
    }));

    register_for_lifecycle(state, for_view.each);
}

fn register_for_lifecycle(state: Rc<RefCell<ForState>>, each: Box<dyn Fn() -> Vec<ForItem>>) {
    let cleanup_state = Rc::clone(&state);
    weave_reactive::on_cleanup(move || {
        let entries = std::mem::take(&mut cleanup_state.borrow_mut().entries);
        dispose_entries(entries);
    });

    let first_run = Cell::new(true);
    weave_reactive::effect(move || {
        let next_items = each();
        if first_run.replace(false) {
            return;
        }
        reconcile_for(&state, next_items);
    });
}

enum ForSlot {
    Existing(KeyedEntry),
    New(String, Box<dyn FnOnce() -> View>),
}

fn reconcile_for(state: &Rc<RefCell<ForState>>, next_items: Vec<ForItem>) {
    let (old_entries, document, ns, end_marker) = {
        let mut st = state.borrow_mut();
        (
            std::mem::take(&mut st.entries),
            st.document.clone(),
            st.ns,
            st.end_marker.clone(),
        )
    };

    let mut old_by_key: HashMap<String, VecDeque<KeyedEntry>> =
        HashMap::with_capacity(old_entries.len());
    for entry in old_entries {
        old_by_key
            .entry(entry.key.clone())
            .or_default()
            .push_back(entry);
    }

    let mut slots = Vec::with_capacity(next_items.len());
    for ForItem { key, render } in next_items {
        if let Some(existing) = old_by_key.get_mut(&key).and_then(VecDeque::pop_front) {
            slots.push(ForSlot::Existing(existing));
        } else {
            slots.push(ForSlot::New(key, render));
        }
    }

    // Dispose removed items outside `ForState` borrow.
    for remaining in old_by_key.into_values() {
        for entry in remaining {
            dispose_shared_branch(&entry.mount);
        }
    }

    let Some(parent) = end_marker.parent_node() else {
        for slot in slots {
            if let ForSlot::Existing(entry) = slot {
                dispose_shared_branch(&entry.mount);
            }
        }
        return;
    };

    // Walk backwards from `end_marker`: existing nodes already right before
    // `anchor` are never moved (preserving focus/scroll/input state); new items
    // are created and mounted directly in their final DOM position.
    let mut anchor = end_marker;
    let mut new_entries_rev = Vec::with_capacity(slots.len());

    for slot in slots.into_iter().rev() {
        match slot {
            ForSlot::Existing(entry) => {
                if let Some(inner) = entry.mount.borrow().as_ref() {
                    for node in inner.nodes.iter().rev() {
                        if node.next_sibling().as_ref() != Some(&anchor) {
                            let _ = parent.insert_before(node, Some(&anchor));
                        }
                        anchor = node.clone();
                    }
                }
                new_entries_rev.push(entry);
            }
            ForSlot::New(key, render) => {
                let ((nodes, listeners), item_scope) = weave_reactive::scope(|| {
                    let (nodes, listeners, hooks) = build_before_with_nodes(
                        render(),
                        &parent,
                        Some(&anchor),
                        document.clone(),
                        ns,
                    );
                    for hook in hooks {
                        hook();
                    }
                    (nodes, listeners)
                });
                if let Some(first) = nodes.first() {
                    anchor = first.clone();
                }
                let branch_rc = Rc::new(RefCell::new(Some(BranchMount::new(
                    item_scope, listeners, nodes,
                ))));
                new_entries_rev.push(KeyedEntry {
                    key,
                    mount: branch_rc,
                });
            }
        }
    }

    new_entries_rev.reverse();
    state.borrow_mut().entries = new_entries_rev;
}

// ---------------------------------------------------------------------------
// Fresh DOM Creation (used by `mount`, `mount_owned`, dynamic branches & fallback)
// ---------------------------------------------------------------------------

fn build_before_with_nodes(
    view: View,
    parent: &Node,
    before: Option<&Node>,
    document: Document,
    ns: Ns,
) -> (Vec<Node>, Listeners, Vec<DeferredHook>) {
    let prev_sibling = match before {
        Some(anchor) => anchor.previous_sibling(),
        None => parent.last_child(),
    };
    let mut mount = Mount::new(document);
    build_before(view, parent, before, &mut mount, ns);
    let nodes = collect_nodes_between(parent, prev_sibling.as_ref(), before);
    (nodes, mount.listeners, mount.hooks)
}

fn build_before(view: View, parent: &Node, before: Option<&Node>, mount: &mut Mount, ns: Ns) {
    match view {
        View::Empty | View::Head(_) => {}
        View::Text(text) => {
            let node = mount.document.create_text_node(&text);
            let _ = parent.insert_before(&node, before);
        }
        View::Dynamic(text) => {
            let node = mount.document.create_text_node("");
            let _ = parent.insert_before(&node, before);
            weave_reactive::effect(move || node.set_data(&text()));
        }
        View::Element(element) => build_element_before(element, parent, before, mount, ns),
        View::Fragment(children) => {
            for child in children {
                build_before(child, parent, before, mount, ns);
            }
        }
        View::Island(island) => build_before((island.body)(), parent, before, mount, ns),
        View::Show(show) => build_show_before(show, parent, before, mount, ns),
        View::For(list) => build_for_before(list, parent, before, mount, ns),
    }
}

fn build_element_before(
    element: Element,
    parent: &Node,
    before: Option<&Node>,
    mount: &mut Mount,
    ns: Ns,
) {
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
    attach_listeners(&node, element.listeners, &mut mount.listeners);
    for hook in element.mount_hooks {
        let el = node.clone();
        mount.hooks.push(Box::new(move || hook(el)));
    }
    for child in element.children {
        build_before(child, &node, None, mount, inner);
    }
    let _ = parent.insert_before(&node, before);
}

fn attach_listeners(
    node: &web_sys::Element,
    listeners: Vec<(std::borrow::Cow<'static, str>, crate::view::Listener)>,
    out: &mut Listeners,
) {
    for (name, mut handler) in listeners {
        let callback = Closure::<dyn FnMut(web_sys::Event)>::new(move |event: web_sys::Event| {
            handler(Event::new(event));
        });
        let _ = node.add_event_listener_with_callback(&name, callback.as_ref().unchecked_ref());
        out.push((node.clone().unchecked_into(), name.into_owned(), callback));
    }
}
