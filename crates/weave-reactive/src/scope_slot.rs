//! A place for one scope at a time, below the scope that made it.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::marker::PhantomData;
use std::rc::Rc;

use crate::batch::batch;
use crate::effect::on_cleanup;
use crate::runtime::{self, Child, Id};
use crate::scope::{Scope, scope};

/// A place for one scope at a time. Make it with [`scope_slot`].
///
/// It is a `Copy` handle, so several event handlers can hold it. Like a signal
/// handle, it belongs to its thread:
///
/// ```compile_fail,E0277
/// fn assert_send<T: Send>() {}
/// assert_send::<weave_reactive::ScopeSlot>();
/// ```
///
/// ```compile_fail,E0277
/// fn assert_sync<T: Sync>() {}
/// assert_sync::<weave_reactive::ScopeSlot>();
/// ```
#[derive(Clone, Copy)]
pub struct ScopeSlot {
    /// The runtime keeps the state as it keeps a signal, so the owner of the
    /// slot removes it, and the handle stays `Copy`.
    id: Id,
    not_send_sync: PhantomData<*const ()>,
}

#[derive(Default)]
struct State {
    scope: RefCell<Option<Scope>>,
    ended: Cell<bool>,
    /// The scope that gave way at the end of `enter` runs its cleanups now.
    replacing: Cell<bool>,
    /// The scope in the slot, for the runtime.
    current: Child,
}

impl State {
    fn clear(&self) {
        // The cleanups are code of the app: no borrow is held while they run.
        let old = self.scope.take();
        if let Some(old) = old {
            old.dispose();
        }
    }

    /// Ends the scope that the new one replaced. Until its cleanups have run,
    /// the slot takes no other call: a cleanup that enters again would else do
    /// so without end. The effects that they wake run after that.
    fn dispose_replaced(&self, replaced: Scope) {
        struct Replacing<'a>(&'a Cell<bool>);
        impl Drop for Replacing<'_> {
            fn drop(&mut self) {
                self.0.set(false);
            }
        }
        batch(|| {
            self.replacing.set(true);
            let _replacing = Replacing(&self.replacing);
            replaced.dispose();
        });
    }
}

/// Makes an empty slot, for a scope that is smaller than the running one: a
/// dialog or a screen inside an island.
///
/// The running scope or effect owns the slot, and the scope in it ends when the
/// owner ends. So call this in the body of the island, not in an event handler.
/// The effects in the slot stop when the effects of the owner do, before the
/// cleanups of the owner run. A slot that is made outside a scope never ends.
///
/// ```
/// use weave_reactive::{on_cleanup, scope, scope_slot};
///
/// let ((), island) = scope(|| {
///     let dialog = scope_slot();
///     // In an event handler:
///     dialog.enter(|| on_cleanup(|| { /* the dialog is closed */ }));
///     dialog.clear();
/// });
/// island.dispose();
/// ```
pub fn scope_slot() -> ScopeSlot {
    let state = Rc::new(State::default());
    let value: Rc<RefCell<dyn Any>> = Rc::new(RefCell::new(Rc::clone(&state)));
    let id = runtime::with(|runtime| {
        runtime.insert_child(Rc::clone(&state.current));
        runtime.insert_signal(value)
    });
    on_cleanup(move || {
        state.ended.set(true);
        state.clear();
    });
    ScopeSlot {
        id,
        not_send_sync: PhantomData,
    }
}

impl ScopeSlot {
    /// The state, or `None` when the owner removed it. A read subscribes
    /// nothing and runs no waiting effect.
    fn state(&self) -> Option<Rc<State>> {
        let value = runtime::with(|runtime| {
            let slot = runtime.signals.get(&self.id)?;
            Some(Rc::clone(&slot.value))
        })?;
        value.borrow().downcast_ref::<Rc<State>>().cloned()
    }

    /// Ends the scope in the slot, then runs `f` in a new one, which the slot
    /// keeps. It works in an event handler, where no scope runs. A signal that
    /// `f` reads subscribes nothing.
    ///
    /// Gives the result of `f`. When the owner of the slot has ended, `f` does
    /// not run and this gives `None`.
    ///
    /// `f` and the cleanups can call `enter` and [`clear`](Self::clear) on the
    /// same slot, and the slot never keeps two scopes. The scope of this call
    /// takes the slot when `f` returns, also when `f` entered or cleared it. A
    /// scope that was in the slot then ends. Its cleanups cannot take the slot
    /// back: there `enter` gives `None` and `clear` does nothing.
    pub fn enter<R>(&self, f: impl FnOnce() -> R) -> Option<R> {
        let state = self.state()?;
        if state.replacing.get() {
            return None;
        }
        state.clear();
        if state.ended.get() {
            return None;
        }
        let (result, new) = scope(f);
        if state.ended.get() {
            new.dispose();
        } else {
            state.current.set(Some(new.id()));
            let replaced = state.scope.replace(Some(new));
            if let Some(replaced) = replaced {
                state.dispose_replaced(replaced);
            }
        }
        Some(result)
    }

    /// Ends the scope in the slot, if there is one. Its cleanups run now.
    pub fn clear(&self) {
        if let Some(state) = self.state()
            && !state.replacing.get()
        {
            state.clear();
        }
    }
}
