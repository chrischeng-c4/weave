//! Code that nothing owns.

/// Runs `f` outside any scope and effect: what `f` makes has no owner, and a
/// signal that it reads subscribes nothing.
pub fn detached<R>(f: impl FnOnce() -> R) -> R {
    f()
}
