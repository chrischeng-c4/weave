//! Code that nothing owns.

use crate::runtime::{self, Id, Owner};

/// Runs `f` outside any scope and effect: what `f` makes has no owner, and a
/// signal that it reads subscribes nothing.
///
/// A callback that no code of the app calls runs like this, for example the
/// function of a timer. It is then the same whether a scope runs at that
/// moment or not.
pub fn detached<R>(f: impl FnOnce() -> R) -> R {
    struct Guard(Option<Id>, Option<Owner>);
    impl Drop for Guard {
        fn drop(&mut self) {
            runtime::with(|runtime| {
                runtime.observer = self.0;
                runtime.owner = self.1;
            });
        }
    }
    let _guard = runtime::with(|runtime| Guard(runtime.observer.take(), runtime.owner.take()));
    f()
}
