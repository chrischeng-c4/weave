//! The state that a call writes: three facts, each with its own signal.

use weave_reactive::{ReadSignal, WriteSignal, signal};

use crate::cancel::Failure;

pub(crate) type Pair<T> = (ReadSignal<T>, WriteSignal<T>);

/// Three facts that do not depend on each other. Each has its own signal, and
/// one batch writes them.
pub(crate) struct State<T, E> {
    pub(crate) value: Pair<Option<T>>,
    pub(crate) error: Pair<Option<Failure<E>>>,
    pub(crate) running: Pair<bool>,
}

impl<T, E> Clone for State<T, E> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T, E> Copy for State<T, E> {}

impl<T: 'static, E: 'static> State<T, E> {
    /// No value, no error, and nothing runs.
    pub(crate) fn new() -> Self {
        Self {
            value: signal(None),
            error: signal(None),
            running: signal(false),
        }
    }

    pub(crate) fn set_error(self, error: Option<Failure<E>>) {
        if error.is_some() || self.error.0.with_untracked(Option::is_some) {
            self.error.1.set(error);
        }
    }

    pub(crate) fn set_running(self, running: bool) {
        if self.running.0.get_untracked() != running {
            self.running.1.set(running);
        }
    }
}
