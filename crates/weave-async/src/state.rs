//! The three facts about a load or a write.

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
    pub(crate) fn new() -> Self {
        Self {
            value: signal(None),
            error: signal(None),
            running: signal(false),
        }
    }

    /// Writes nothing when the value is equal.
    pub(crate) fn set_value(self, value: Option<T>)
    where
        T: PartialEq,
    {
        if self.value.0.with_untracked(|old| *old != value) {
            self.value.1.set(value);
        }
    }

    pub(crate) fn clear_value(self) {
        clear(self.value);
    }

    pub(crate) fn set_error(self, error: Option<Failure<E>>) {
        clear(self.error);
        if error.is_some() {
            self.error.1.set(error);
        }
    }

    pub(crate) fn set_running(self, running: bool) {
        if self.running.0.get_untracked() != running {
            self.running.1.set(running);
        }
    }
}

/// Writes nothing when there is no value. The drop of the value is code of the
/// app, so it runs after the borrow of the signal.
pub(crate) fn clear<T: 'static>((read, write): Pair<Option<T>>) {
    if read.with_untracked(Option::is_some) {
        let mut old = None;
        write.update(|value| old = value.take());
        drop(old);
    }
}
