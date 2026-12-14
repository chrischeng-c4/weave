//! Merged notices from any thread to the UI thread.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};

use crate::sender::{Inbox, Wake};

/// Says "something changed" from any thread. Made by [`crate::Setup::notifier`].
///
/// It carries no value. Many notices before one `wake` of the app run the
/// receiver one time. Use a [`crate::Sender`] when each value counts.
#[derive(Clone)]
pub struct Notifier {
    pending: Weak<AtomicBool>,
    wake: Wake,
}

impl Notifier {
    /// Marks a change and wakes the app.
    ///
    /// Returns false when the app has ended: a long task can stop then. True
    /// does not promise that the receiver runs, because the app can end before
    /// it wakes.
    pub fn notify(&self) -> bool {
        let Some(pending) = self.pending.upgrade() else {
            return false;
        };
        // A swap, not a store: the receiver then sees what each notifier wrote
        // before its notice, not only what the last one wrote.
        pending.swap(true, Ordering::AcqRel);
        (self.wake)();
        true
    }
}

pub(crate) fn channel(wake: Wake) -> (Notifier, Inbox<()>) {
    let pending: Arc<AtomicBool> = Arc::default();
    let notifier = Notifier {
        pending: Arc::downgrade(&pending),
        wake,
    };
    let inbox = Inbox::new(move |mut receive| {
        Box::new(move || {
            // The mark goes before the receiver runs. A notice that comes
            // during the run sets it again, for the next wake.
            if pending.swap(false, Ordering::AcqRel) {
                receive(());
                true
            } else {
                false
            }
        })
    });
    (notifier, inbox)
}
