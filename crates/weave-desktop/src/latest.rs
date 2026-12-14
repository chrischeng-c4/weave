//! Single-slot conflating channel from any thread to the UI thread.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use crate::sender::{Inbox, Wake};

type Slot<T> = Mutex<Option<T>>;

/// Sends the latest value from any thread to the UI thread, overwriting any
/// unread value. Made by [`crate::Setup::latest`].
///
/// Unlike [`crate::Sender`], this channel keeps at most one pending value:
/// repeated calls to [`LatestSender::send`] before the UI wakes overwrite the
/// slot and trigger only one wake. Ideal for telemetry, system metrics, and
/// live queries where only the freshest snapshot matters.
pub struct LatestSender<T> {
    slot: Weak<Slot<T>>,
    wake: Wake,
}

impl<T> Clone for LatestSender<T> {
    fn clone(&self) -> Self {
        Self {
            slot: Weak::clone(&self.slot),
            wake: Arc::clone(&self.wake),
        }
    }
}

impl<T: Send> LatestSender<T> {
    /// Stores `value`, replacing any unread value, and wakes the app once if
    /// the slot was previously empty.
    ///
    /// Returns `false` and drops `value` when the app has ended.
    pub fn send(&self, value: T) -> bool {
        let Some(slot) = self.slot.upgrade() else {
            return false;
        };
        let previous = lock(&slot).replace(value);
        let was_empty = previous.is_none();
        // Drop any overwritten value outside the mutex.
        drop(previous);
        if was_empty {
            (self.wake)();
        }
        true
    }
}

/// Makes a conflating sender and its inbox. The inbox owns the slot: when it
/// is dropped, the sender has nowhere to send.
pub(crate) fn channel<T: Send + 'static>(wake: Wake) -> (LatestSender<T>, Inbox<T>) {
    let slot: Arc<Slot<T>> = Arc::default();
    let sender = LatestSender {
        slot: Arc::downgrade(&slot),
        wake,
    };
    let inbox = Inbox::new(move |mut receive: Box<dyn FnMut(T)>| {
        Box::new(move || {
            // Take the latest value before calling the receiver, so a value
            // sent during `receive` lands in an empty slot and wakes again.
            let next = lock(&slot).take();
            if let Some(value) = next {
                receive(value);
                true
            } else {
                false
            }
        })
    });
    (sender, inbox)
}

fn lock<T>(slot: &Slot<T>) -> MutexGuard<'_, Option<T>> {
    slot.lock().unwrap_or_else(PoisonError::into_inner)
}
