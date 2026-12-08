//! Effects: functions that run again when a signal they read changes.

use std::cell::RefCell;
use std::rc::Rc;

use crate::runtime::{self, Garbage, Id, Owner};

/// Runs `f` now, and again each time a signal that the last run read changes.
///
/// The current scope or effect owns the new effect. Signals and effects that
/// `f` makes belong to this effect, and are removed before each new run.
pub fn effect(f: impl FnMut() + 'static) {
    let function: Rc<RefCell<dyn FnMut()>> = Rc::new(RefCell::new(f));
    let id = runtime::with(|runtime| runtime.insert_effect(function));
    run(id);
}

pub(crate) fn run(id: Id) {
    let function =
        runtime::with(|runtime| runtime.effects.get(&id).map(|slot| Rc::clone(&slot.run)));
    let Some(function) = function else {
        return;
    };
    // An effect that writes a signal it also reads would start itself again
    // while it runs. The borrow fails in that case, and the inner run is skipped.
    let Ok(mut function) = function.try_borrow_mut() else {
        return;
    };
    let mut garbage = Garbage::default();
    let previous = runtime::with(|runtime| {
        runtime.reset_effect(id, &mut garbage);
        (
            runtime.observer.replace(id),
            runtime.owner.replace(Owner::Effect(id)),
        )
    });
    drop(garbage);
    function();
    runtime::with(|runtime| {
        runtime.observer = previous.0;
        runtime.owner = previous.1;
    });
}

/// Runs `f` without subscribing the running effect to the signals that `f` reads.
pub fn untrack<R>(f: impl FnOnce() -> R) -> R {
    let previous = runtime::with(|runtime| runtime.observer.take());
    let result = f();
    runtime::with(|runtime| runtime.observer = previous);
    result
}
