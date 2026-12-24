//! The three facts about a load or a write.

use weave_reactive::{ReadSignal, WriteSignal, signal};

use crate::cancel::Failure;

pub(crate) type Pair<T> = (ReadSignal<T>, WriteSignal<T>);

/// Three facts that do not depend on each other. Each has its own signal, and
/// one batch writes them.
///
/// A function that takes a value or an error out gives it to its caller. The
/// drop is code of the app, which can end the scope of the signals: the caller
/// drops it after its last write.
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

    /// Writes nothing when the value is equal, and gives it back.
    #[must_use = "drop it after the last write"]
    pub(crate) fn set_value(self, value: Option<T>) -> Option<T>
    where
        T: PartialEq,
    {
        if self.value.0.with_untracked(|old| *old == value) {
            return value;
        }
        replace(self.value, value)
    }

    #[must_use = "drop it after the last write"]
    pub(crate) fn clear_value(self) -> Option<T> {
        replace(self.value, None)
    }

    #[must_use = "drop it after the last write"]
    pub(crate) fn set_error(self, error: Option<Failure<E>>) -> Option<Failure<E>> {
        replace(self.error, error)
    }

    pub(crate) fn set_running(self, running: bool) {
        if self.running.0.get_untracked() != running {
            self.running.1.set(running);
        }
    }
}

/// Gives the old value. Writes nothing when there is none before and after.
fn replace<T: 'static>((read, write): Pair<Option<T>>, value: Option<T>) -> Option<T> {
    if value.is_none() && read.with_untracked(Option::is_none) {
        return None;
    }
    let mut old = value;
    write.update(|place| std::mem::swap(place, &mut old));
    old
}
