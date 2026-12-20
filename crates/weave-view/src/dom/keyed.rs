//! Hydrate and reconcile keyed items while preserving the identity of surviving nodes.

use super::build::build_before_with_nodes;
use super::hydration::{Cursor, HydrationMismatch};
use super::{
    BranchMount, DeferredHook, Mount, Ns, SharedBranch, dispose_shared_branch, push_scoped_hooks,
};
use crate::control::{ForItem, ForView, ItemMount, ItemUpdate};
use crate::escape;
use crate::keyed_order::stay;
use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use wasm_bindgen::JsCast;
use web_sys::{Document, Node};

struct KeyedEntry {
    key: String,
    mount: SharedBranch,
    update: ItemUpdate,
}

struct ForState {
    document: Document,
    ns: Ns,
    end_marker: Node,
    entries: Vec<KeyedEntry>,
    /// False while the list hydrates: it changes nothing then.
    ready: bool,
    /// The newest items that came while the list was not ready.
    missed: Option<Vec<ForItem>>,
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
    let mut list_cursor = cursor.between(&start_marker, &end_marker);
    let state = Rc::new(RefCell::new(ForState {
        document: mount.document.clone(),
        ns,
        end_marker,
        entries: Vec::new(),
        ready: false,
        missed: None,
    }));
    let item_mount: Rc<ItemMount> = Rc::new(for_view.mount);

    let initial_items =
        register_for_lifecycle(Rc::clone(&state), for_view.each, Rc::clone(&item_mount));
    let mut entries: Vec<KeyedEntry> = Vec::with_capacity(initial_items.len());
    let mut pending_hooks: Vec<DeferredHook> = Vec::new();

    for ForItem { key, value } in initial_items {
        let expected_open = format!("weave:k:{}", escape::escape_comment_key(&key));
        let Ok((key_start, key_end)) = list_cursor.take_region(
            &expected_open,
            |data| data.starts_with("weave:k:"),
            "/weave:k",
        ) else {
            dispose_entries(entries);
            return Err(HydrationMismatch);
        };
        let mut update = None;
        let Ok((mut branch, inner_hooks)) =
            list_cursor.hydrate_branch(&key_start, &key_end, &mount.document, ns, || {
                let (render, item_update) = item_mount(value);
                update = Some(item_update);
                render()
            })
        else {
            dispose_entries(entries);
            return Err(HydrationMismatch);
        };
        let Some(update) = update else {
            dispose_entries(entries);
            return Err(HydrationMismatch);
        };
        // Each key's markers move together with its DOM nodes during reorder.
        branch.nodes.insert(0, key_start);
        branch.nodes.push(key_end);
        let branch_rc = Rc::new(RefCell::new(Some(branch)));
        push_scoped_hooks(&mut pending_hooks, &branch_rc, inner_hooks);
        entries.push(KeyedEntry {
            key,
            mount: branch_rc,
            update,
        });
    }

    if !list_cursor.is_at_end() {
        dispose_entries(entries);
        return Err(HydrationMismatch);
    }

    state.borrow_mut().entries = entries;
    // The list starts to change when the whole island has hydrated. A
    // mismatch drops the hooks, so the list then builds nothing more.
    mount.hooks.push(Box::new(move || {
        weave_reactive::batch(|| activate(&state, &item_mount));
    }));
    mount.hooks.extend(pending_hooks);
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
    let state = Rc::new(RefCell::new(ForState {
        document: mount.document.clone(),
        ns,
        end_marker: end_marker.clone(),
        entries: Vec::new(),
        ready: true,
        missed: None,
    }));
    let item_mount: Rc<ItemMount> = Rc::new(for_view.mount);

    // In a batch, a write of an item to the list runs the effect of the list
    // after all items are there.
    weave_reactive::batch(|| {
        let initial_items =
            register_for_lifecycle(Rc::clone(&state), for_view.each, Rc::clone(&item_mount));
        let mut entries = Vec::with_capacity(initial_items.len());
        for item in initial_items {
            entries.push(build_item(
                item,
                &item_mount,
                parent,
                &end_marker,
                &mount.document,
                ns,
                &mut mount.hooks,
            ));
        }
        state.borrow_mut().entries = entries;
    });
}

/// Builds one item with its two markers before `before`.
fn build_item(
    ForItem { key, value }: ForItem,
    item_mount: &ItemMount,
    parent: &Node,
    before: &Node,
    document: &Document,
    ns: Ns,
    hooks: &mut Vec<DeferredHook>,
) -> KeyedEntry {
    let open = format!("weave:k:{}", escape::escape_comment_key(&key));
    let start: Node = document.create_comment(&open).into();
    let end: Node = document.create_comment("/weave:k").into();
    let _ = parent.insert_before(&start, Some(before));
    let ((update, listeners, inner_hooks), item_scope) = weave_reactive::scope(|| {
        let (render, update) = item_mount(value);
        let (_, listeners, hooks) =
            build_before_with_nodes(render(), parent, Some(before), document.clone(), ns);
        (update, listeners, hooks)
    });
    let _ = parent.insert_before(&end, Some(before));
    let branch_rc = Rc::new(RefCell::new(Some(BranchMount::new(
        item_scope,
        listeners,
        vec![start, end],
    ))));
    push_scoped_hooks(hooks, &branch_rc, inner_hooks);
    KeyedEntry {
        key,
        mount: branch_rc,
        update,
    }
}

/// Makes the effect of the list and gives the first items. The effect comes
/// before the items, so it runs before their effects when one write reaches
/// both: a removed item is gone before its effects would run.
fn register_for_lifecycle(
    state: Rc<RefCell<ForState>>,
    each: Box<dyn Fn() -> Vec<ForItem>>,
    item_mount: Rc<ItemMount>,
) -> Vec<ForItem> {
    let cleanup_state = Rc::clone(&state);
    weave_reactive::on_cleanup(move || {
        let (entries, missed) = {
            let mut st = cleanup_state.borrow_mut();
            (std::mem::take(&mut st.entries), st.missed.take())
        };
        drop(missed);
        dispose_entries(entries);
    });

    let initial: Rc<RefCell<Option<Vec<ForItem>>>> = Rc::default();
    let first_run = Cell::new(true);
    let first_items = Rc::clone(&initial);
    weave_reactive::effect(move || {
        let next_items = each();
        if first_run.replace(false) {
            first_items.replace(Some(next_items));
            return;
        }
        if !state.borrow().ready {
            state.borrow_mut().missed = Some(next_items);
            return;
        }
        reconcile_for(&state, next_items, &item_mount);
    });
    initial.take().unwrap_or_default()
}

/// Ends the hydration of a list, and shows the items that came during it.
fn activate(state: &Rc<RefCell<ForState>>, item_mount: &ItemMount) {
    let missed = {
        let mut st = state.borrow_mut();
        st.ready = true;
        st.missed.take()
    };
    if let Some(items) = missed {
        reconcile_for(state, items, item_mount);
    }
}

enum ForSlot {
    Kept(usize, KeyedEntry, Box<dyn Any>),
    New(ForItem),
}

/// The focused node of the document or shadow root that holds `node`.
fn focused(node: &Node) -> Option<Node> {
    js_sys::Reflect::get(&node.get_root_node(), &"activeElement".into())
        .ok()?
        .dyn_into()
        .ok()
}

fn holds(entry: &KeyedEntry, node: &Node) -> bool {
    entry
        .mount
        .borrow()
        .as_ref()
        .is_some_and(|branch| branch.live_nodes().iter().any(|n| n.contains(Some(node))))
}

fn reconcile_for(state: &Rc<RefCell<ForState>>, next_items: Vec<ForItem>, item_mount: &ItemMount) {
    let (old_entries, document, ns, end_marker) = {
        let mut st = state.borrow_mut();
        (
            std::mem::take(&mut st.entries),
            st.document.clone(),
            st.ns,
            st.end_marker.clone(),
        )
    };

    let mut old_by_key: HashMap<String, VecDeque<(usize, KeyedEntry)>> =
        HashMap::with_capacity(old_entries.len());
    for (position, entry) in old_entries.into_iter().enumerate() {
        old_by_key
            .entry(entry.key.clone())
            .or_default()
            .push_back((position, entry));
    }

    let mut slots = Vec::with_capacity(next_items.len());
    for item in next_items {
        match old_by_key.get_mut(&item.key).and_then(VecDeque::pop_front) {
            Some((position, entry)) => slots.push(ForSlot::Kept(position, entry, item.value)),
            None => slots.push(ForSlot::New(item)),
        }
    }

    // First the removed items, outside the `ForState` borrow: none of their
    // effects runs for what comes next.
    for remaining in old_by_key.into_values() {
        for (_, entry) in remaining {
            dispose_shared_branch(&entry.mount);
        }
    }

    let Some(parent) = end_marker.parent_node() else {
        for slot in slots {
            if let ForSlot::Kept(_, entry, _) = slot {
                dispose_shared_branch(&entry.mount);
            }
        }
        return;
    };

    // The effects that read an item run after this function returns.
    let mut positions = Vec::new();
    let mut pinned = None;
    // `activeElement` is nearly always set: only look at the items when the
    // focus is inside the parent of the list.
    let active = focused(&end_marker).filter(|node| parent.contains(Some(node)));
    let slots: Vec<_> = slots
        .into_iter()
        .map(|slot| match slot {
            ForSlot::Kept(position, entry, value) => {
                if active.as_ref().is_some_and(|node| holds(&entry, node)) {
                    pinned = Some(positions.len());
                }
                positions.push(position);
                (entry.update)(value);
                Ok(entry)
            }
            ForSlot::New(item) => Err(item),
        })
        .collect();
    let mut stays = stay(&positions, pinned);

    // Walk backwards from `end_marker`: a kept item that stays is not touched,
    // the others are put before the item that follows them.
    let mut anchor = end_marker;
    let mut entries = Vec::with_capacity(slots.len());
    let mut hooks = Vec::new();
    for slot in slots.into_iter().rev() {
        let entry = match slot {
            Ok(entry) => {
                let in_place = stays.pop().unwrap_or(false);
                if let Some(branch) = entry.mount.borrow().as_ref() {
                    // An item that stays needs only its first node.
                    if in_place {
                        if let Some(first) = branch.nodes.first() {
                            anchor = first.clone();
                        }
                    } else {
                        let nodes = branch.live_nodes();
                        for node in &nodes {
                            let _ = parent.insert_before(node, Some(&anchor));
                        }
                        if let Some(first) = nodes.first() {
                            anchor = first.clone();
                        }
                    }
                }
                entry
            }
            Err(item) => {
                let entry = build_item(
                    item, item_mount, &parent, &anchor, &document, ns, &mut hooks,
                );
                if let Some(first) = entry.mount.borrow().as_ref().and_then(|b| b.nodes.first()) {
                    anchor = first.clone();
                }
                entry
            }
        };
        entries.push(entry);
    }

    entries.reverse();
    state.borrow_mut().entries = entries;
    for hook in hooks {
        hook();
    }
}
