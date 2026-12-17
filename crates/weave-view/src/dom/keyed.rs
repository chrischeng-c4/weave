//! Hydrate and reconcile keyed items while preserving the identity of surviving nodes.

use super::build::build_before_with_nodes;
use super::hydration::{Cursor, HydrationMismatch};
use super::{
    BranchMount, DeferredHook, Mount, Ns, SharedBranch, dispose_shared_branch, push_scoped_hooks,
};
use crate::control::{ForItem, ForView};
use crate::escape;
use crate::view::View;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use web_sys::{Document, Node};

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

pub(super) fn hydrate_for(
    for_view: ForView,
    cursor: &mut Cursor,
    mount: &mut Mount,
    ns: Ns,
) -> Result<(), HydrationMismatch> {
    let (start_marker, end_marker) =
        cursor.take_region("weave:f", |data| data == "weave:f", "/weave:f")?;
    let initial_items = weave_reactive::untrack(|| (for_view.each)());

    let mut list_cursor = cursor.between(&start_marker, &end_marker);
    let mut entries: Vec<KeyedEntry> = Vec::with_capacity(initial_items.len());
    let mut pending_hooks: Vec<DeferredHook> = Vec::new();

    for ForItem { key, render } in initial_items {
        let expected_open = format!("weave:k:{}", escape::escape_comment_key(&key));
        let Ok((key_start, key_end)) = list_cursor.take_region(
            &expected_open,
            |data| data.starts_with("weave:k:"),
            "/weave:k",
        ) else {
            dispose_entries(entries);
            return Err(HydrationMismatch);
        };
        let Ok((mut branch, inner_hooks)) =
            list_cursor.hydrate_branch(&key_start, &key_end, &mount.document, ns, render)
        else {
            dispose_entries(entries);
            return Err(HydrationMismatch);
        };
        // Move each key's markers together with its DOM nodes during reorder.
        branch.nodes.insert(0, key_start);
        branch.nodes.push(key_end);
        let branch_rc = Rc::new(RefCell::new(Some(branch)));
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

pub(super) fn build_for_before(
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
