//! Scopes: owners of signals and effects.

use crate::runtime::{self, Garbage, Id, Owner};

/// The owner of the signals and effects made inside one call of [`scope`].
#[must_use = "a scope that is not disposed keeps its signals and effects for the life of the thread"]
pub struct Scope {
    id: Id,
}

/// Runs `f` in a new scope. Returns the result of `f` and the scope.
///
/// No effect is running inside `f`, so a signal read there subscribes nothing.
pub fn scope<R>(f: impl FnOnce() -> R) -> (R, Scope) {
    let (id, previous) = runtime::with(|runtime| {
        let id = runtime.insert_scope();
        let previous = (
            runtime.observer.take(),
            runtime.owner.replace(Owner::Scope(id)),
        );
        (id, previous)
    });
    let result = f();
    runtime::with(|runtime| {
        runtime.observer = previous.0;
        runtime.owner = previous.1;
    });
    (result, Scope { id })
}

impl Scope {
    /// Removes the signals and effects of the scope. Its effects do not run again.
    pub fn dispose(self) {
        let mut garbage = Garbage::default();
        runtime::with(|runtime| runtime.remove_scope(self.id, &mut garbage));
    }

    /// Keeps the scope for the life of the thread. Use it for an island in the browser.
    pub fn leak(self) {}
}
