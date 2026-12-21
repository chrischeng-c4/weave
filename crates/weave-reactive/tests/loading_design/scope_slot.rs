//! A place for one scope at a time, below the scope that made it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use weave_reactive::{Scope, on_cleanup, scope};

#[derive(Clone)]
pub struct ScopeSlot(Rc<Inner>);

#[derive(Default)]
struct Inner {
    scope: RefCell<Option<Scope>>,
    ended: Cell<bool>,
}

/// Makes an empty slot. The running scope owns it: call this in the body of
/// the island, not in an event handler.
pub fn scope_slot() -> ScopeSlot {
    let slot = ScopeSlot(Rc::default());
    let owned = slot.clone();
    on_cleanup(move || {
        owned.0.ended.set(true);
        owned.clear();
    });
    slot
}

impl ScopeSlot {
    /// Ends the scope in the slot, then runs `f` in a new one. An event handler
    /// can call this. `None`, without a run of `f`, when the owner has ended.
    pub fn enter<R>(&self, f: impl FnOnce() -> R) -> Option<R> {
        self.clear();
        if self.0.ended.get() {
            return None;
        }
        let (result, new) = scope(f);
        // `f` can enter the same slot, or end the owner: the last call wins.
        self.clear();
        if self.0.ended.get() {
            new.dispose();
        } else {
            self.0.scope.replace(Some(new));
        }
        Some(result)
    }

    /// Ends the scope in the slot, if there is one.
    pub fn clear(&self) {
        // Its cleanups are code of the app: no borrow is held while they run.
        let old = self.0.scope.take();
        if let Some(old) = old {
            old.dispose();
        }
    }
}
