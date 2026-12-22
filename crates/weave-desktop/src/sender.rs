//! The way from a background thread to the UI thread.

use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

pub(crate) type Wake = Arc<dyn Fn() + Send + Sync>;

type Queue<T> = Mutex<VecDeque<T>>;

/// Sends values from any thread to the UI thread. Made by
/// [`crate::Setup::sender`].
pub struct Sender<T> {
    queue: Weak<Queue<T>>,
    wake: Wake,
}

impl<T> Clone for Sender<T> {
    fn clone(&self) -> Self {
        Self {
            queue: Weak::clone(&self.queue),
            wake: Arc::clone(&self.wake),
        }
    }
}

impl<T: Send> Sender<T> {
    /// Queues `value` and wakes the app.
    ///
    /// Returns false, and drops the value, when the app has ended: a long task
    /// can stop then. True does not promise that the value arrives, because the
    /// app can end before it wakes.
    pub fn send(&self, value: T) -> bool {
        let Some(queue) = self.queue.upgrade() else {
            return false;
        };
        lock(&queue).push_back(value);
        (self.wake)();
        true
    }
}

/// Delivers what is queued. Runs on the UI thread at each `wake` and returns
/// `true` if at least one value or notice was delivered.
pub(crate) type Pump = Box<dyn FnMut() -> bool>;

type Connect<T> = Box<dyn FnOnce(Box<dyn FnMut(T)>) -> Pump>;

/// The UI side of a [`Sender`], a [`crate::LatestSender`] or a
/// [`crate::Notifier`] that has no receiver yet. Give it to
/// [`crate::Setup::receive`]. When it is dropped, the sending side has nowhere
/// to send.
#[must_use = "give it to `Setup::receive`, or nothing is delivered"]
pub struct Inbox<T>(Connect<T>);

impl<T> Inbox<T> {
    pub(crate) fn new(connect: impl FnOnce(Box<dyn FnMut(T)>) -> Pump + 'static) -> Self {
        Self(Box::new(connect))
    }

    pub(crate) fn connect(self, receive: Box<dyn FnMut(T)>) -> Pump {
        (self.0)(receive)
    }
}

/// Makes a sender and its inbox. The inbox owns the queue: when it is dropped,
/// the sender has nowhere to send.
pub(crate) fn channel<T: Send + 'static>(wake: Wake) -> (Sender<T>, Inbox<T>) {
    let queue: Arc<Queue<T>> = Arc::default();
    let sender = Sender {
        queue: Arc::downgrade(&queue),
        wake,
    };
    let inbox = Inbox::new(move |mut receive: Box<dyn FnMut(T)>| {
        Box::new(move || {
            // Take what is ready now. A thread that sends all the time then
            // cannot hold the UI thread here: its later values come with the
            // next wake.
            let ready = std::mem::take(&mut *lock(&queue));
            if ready.is_empty() {
                return false;
            }
            // These values have no other wake, so a panic on one waits.
            let mut panic = None;
            for value in ready {
                let ended = catch_unwind(AssertUnwindSafe(|| receive(value)));
                panic = panic.or(ended.err());
            }
            if let Some(panic) = panic {
                resume_unwind(panic);
            }
            true
        })
    });
    (sender, inbox)
}

fn lock<T>(queue: &Queue<T>) -> MutexGuard<'_, VecDeque<T>> {
    queue.lock().unwrap_or_else(PoisonError::into_inner)
}
