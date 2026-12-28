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
    struct ScopeGuard(Option<Id>, Option<Owner>);
    impl Drop for ScopeGuard {
        fn drop(&mut self) {
            runtime::with(|runtime| {
                runtime.observer = self.0;
                runtime.owner = self.1;
            });
        }
    }
    let _guard = ScopeGuard(previous.0, previous.1);
    let result = f();
    drop(_guard);
    (result, Scope { id })
}

impl Scope {
    pub(crate) fn id(&self) -> Id {
        self.id
    }

    /// Stops the effects of the scope, runs its cleanups, then removes its
    /// signals and effects.
    ///
    /// The effects, nested ones too, stop first: a write in a cleanup does not
    /// run them. The cleanups then run, newest first. Signals are still
    /// readable and writable in them, and the effects of other scopes still
    /// react. See [`crate::on_cleanup`].
    pub fn dispose(self) {
        #[cfg(not(target_arch = "wasm32"))]
        struct Remove(Id);
        #[cfg(not(target_arch = "wasm32"))]
        impl Drop for Remove {
            fn drop(&mut self) {
                let mut garbage = Garbage::default();
                runtime::with(|runtime| runtime.remove_scope(self.0, &mut garbage));
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        let _remove = Remove(self.id);
        let cleanups = runtime::with(|runtime| runtime.take_cleanups(Owner::Scope(self.id)));
        // A cleanup is user code: it runs outside the runtime borrow, and it
        // does not subscribe the effect that may be running.
        crate::effect::untrack(|| {
            for cleanup in cleanups {
                cleanup();
            }
        });
        #[cfg(target_arch = "wasm32")]
        {
            let mut garbage = Garbage::default();
            runtime::with(|runtime| runtime.remove_scope(self.id, &mut garbage));
        }
    }

    /// Runs `f` with this scope as the current owner and no active observer.
    ///
    /// Signals, effects and cleanups made inside `f` belong to this scope.
    pub fn with<R>(&self, f: impl FnOnce() -> R) -> R {
        let previous = runtime::with(|runtime| {
            (
                runtime.observer.take(),
                runtime.owner.replace(Owner::Scope(self.id)),
            )
        });
        struct Guard(Option<Id>, Option<Owner>);
        impl Drop for Guard {
            fn drop(&mut self) {
                runtime::with(|runtime| {
                    runtime.observer = self.0;
                    runtime.owner = self.1;
                });
            }
        }
        let _guard = Guard(previous.0, previous.1);
        f()
    }

    /// Keeps the scope for the life of the thread. Use it for an island in the browser.
    pub fn leak(self) {}
}
