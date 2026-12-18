//! Walk server-rendered nodes and match them against the view tree.

use super::build::attach_listeners;
use super::keyed::hydrate_for;
use super::show::hydrate_show;
use super::{
    BranchMount, DeferredHook, Listeners, Mount, Ns, collect_nodes_between, comment_data,
    is_raw_or_rcdata, release_listeners,
};
use crate::view::{AttrValue, Element, View};
use wasm_bindgen::JsCast;
use web_sys::{Document, Node};

pub(super) struct HydrationMismatch;

/// Cursor walking existing child nodes of `parent` up to an optional exclusive
/// `end` boundary node.
pub(super) struct Cursor {
    parent: Node,
    current: Option<Node>,
    end: Option<Node>,
    prev_was_text: bool,
    allow_markers: bool,
}

impl Cursor {
    /// Consume a complete marker pair, respecting nested regions and this
    /// cursor's own end boundary. Item keys are checked only on the opener.
    pub(super) fn take_region(
        &mut self,
        open: &str,
        nested: impl Fn(&str) -> bool,
        close: &str,
    ) -> Result<(Node, Node), HydrationMismatch> {
        if !self.allow_markers || self.peek().and_then(comment_data).as_deref() != Some(open) {
            return Err(HydrationMismatch);
        }
        let start = self.next_node().ok_or(HydrationMismatch)?;
        let end = find_matching_comment(self, nested, close)?;
        Ok((start, end))
    }

    pub(super) fn between(&self, start: &Node, end: &Node) -> Self {
        Self {
            parent: self.parent.clone(),
            current: start.next_sibling(),
            end: Some(end.clone()),
            prev_was_text: false,
            allow_markers: self.allow_markers,
        }
    }

    /// Attach a branch atomically. A mismatch must release listeners and
    /// dispose the scope before the caller can fall back to a fresh tree.
    pub(super) fn hydrate_branch(
        &self,
        start: &Node,
        end: &Node,
        document: &Document,
        ns: Ns,
        build: impl FnOnce() -> View,
    ) -> Result<(BranchMount, Vec<DeferredHook>), HydrationMismatch> {
        let mut mount = Mount::new(document.clone());
        let (outcome, scope) = weave_reactive::scope(|| {
            let view = build();
            let mut inner = self.between(start, end);
            hydrate_view(view, &mut inner, &mut mount, ns)?;
            inner.is_at_end().then_some(()).ok_or(HydrationMismatch)
        });
        if let Err(error) = outcome {
            scope.dispose();
            release_listeners(mount.listeners);
            return Err(error);
        }
        let nodes = collect_nodes_between(&self.parent, Some(start), Some(end));
        Ok((BranchMount::new(scope, mount.listeners, nodes), mount.hooks))
    }

    pub(super) fn is_at_end(&self) -> bool {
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

pub(super) fn try_hydrate_roots(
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
