//! Shared reactive state keyed by `(&'static str, TypeId)`.
//!
//! Two islands on the same page can read and write the same signal by calling
//! [`shared_signal`] with the same key and value type. On the server, wrap each
//! render in [`with_shared_scope`] (or call [`reset_shared_signals`]) so state
//! never leaks across requests.

use std::any::{Any, TypeId};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use crate::effect::untrack;
use crate::runtime::{self, Garbage, Id};
use crate::signal::{self, ReadSignal, WriteSignal};

type Key = (&'static str, TypeId);

thread_local! {
    static SHARED: RefCell<HashMap<Key, Id>> = RefCell::new(HashMap::new());
}

/// Returns the shared signal for `(key, TypeId::of::<T>())`, creating it with
/// `init` if it does not exist yet in the current shared scope.
///
/// A shared signal is not owned by the active [`crate::Scope`] or effect, so
/// disposing one island does not invalidate the signal for other islands on the
/// same page. In the browser (`wasm32`), it lives for the page; on the server,
/// [`with_shared_scope`] clears it after each render.
pub fn shared_signal<T: Clone + 'static>(
    key: &'static str,
    init: impl FnOnce() -> T,
) -> (ReadSignal<T>, WriteSignal<T>) {
    let lookup = (key, TypeId::of::<T>());
    if let Some(id) = lookup_alive(lookup) {
        return signal::pair(id);
    }

    // Run `init` outside both `SHARED` and `RUNTIME` borrows, and untracked so
    // initialising a shared signal does not subscribe an enclosing effect.
    let value: Rc<RefCell<dyn Any>> = Rc::new(RefCell::new(untrack(init)));

    // Re-check in case `init` re-entrantly created the same shared signal.
    if let Some(id) = lookup_alive(lookup) {
        drop(value);
        return signal::pair(id);
    }

    let id = runtime::with(|runtime| runtime.insert_signal_in(value, None));
    SHARED.with(|map| {
        map.borrow_mut().insert(lookup, id);
    });
    signal::pair(id)
}

fn lookup_alive(key: Key) -> Option<Id> {
    let id = SHARED.with(|map| map.borrow().get(&key).copied())?;
    let alive = runtime::with(|runtime| runtime.has_signal(id));
    if alive {
        Some(id)
    } else {
        SHARED.with(|map| {
            map.borrow_mut().remove(&key);
        });
        None
    }
}

/// Clears all shared signals in the current thread-local registry and removes
/// their backing slots from the runtime.
pub fn reset_shared_signals() {
    let entries = SHARED.with(|map| std::mem::take(&mut *map.borrow_mut()));
    remove_entries(entries);
}

/// Runs `f` with an isolated shared-signal registry.
///
/// Any outer shared signals are hidden during `f` and restored when `f`
/// returns (or unwinds). Shared signals created inside `f` are removed from
/// the runtime on exit, so SSR renders never leak state or memory across
/// requests.
pub fn with_shared_scope<R>(f: impl FnOnce() -> R) -> R {
    let previous = SHARED.with(|map| std::mem::take(&mut *map.borrow_mut()));
    struct Guard {
        previous: HashMap<Key, Id>,
    }
    impl Drop for Guard {
        fn drop(&mut self) {
            let created = SHARED.with(|map| {
                std::mem::replace(&mut *map.borrow_mut(), std::mem::take(&mut self.previous))
            });
            remove_entries(created);
        }
    }
    let _guard = Guard { previous };
    f()
}

fn remove_entries(entries: HashMap<Key, Id>) {
    if entries.is_empty() {
        return;
    }
    let mut garbage = Garbage::default();
    runtime::with(|runtime| {
        runtime.remove_signals(entries.into_values(), &mut garbage);
    });
    drop(garbage);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shared_key_with_a_retired_slot_initializes_again() {
        with_shared_scope(|| {
            let (old, _) = shared_signal("shared", || 2);
            assert_eq!(old.get(), 2);
            let key = ("shared", TypeId::of::<i32>());
            let id = lookup_alive(key).unwrap();
            let mut garbage = Garbage::default();
            runtime::with(|rt| rt.remove_signals([id], &mut garbage));
            drop(garbage);
            let (new, _) = shared_signal("shared", || 3);
            assert_eq!(new.get(), 3);
            assert_ne!(lookup_alive(key), Some(id));
        });
    }
}
