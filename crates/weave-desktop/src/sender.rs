//! The way from a background thread to the UI thread.

use std::collections::VecDeque;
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

/// Makes a sender and the function that delivers what is queued. The function
/// owns the queue: when it is dropped, the sender has nowhere to send.
pub(crate) fn channel<T: Send + 'static>(
    wake: Wake,
    mut receive: impl FnMut(T) + 'static,
) -> (Sender<T>, Box<dyn FnMut()>) {
    let queue: Arc<Queue<T>> = Arc::default();
    let sender = Sender {
        queue: Arc::downgrade(&queue),
        wake,
    };
    let inbox = move || {
        // Take what is ready now. A thread that sends all the time then cannot
        // hold the UI thread here: its later values come with the next wake.
        let ready = std::mem::take(&mut *lock(&queue));
        ready.into_iter().for_each(&mut receive);
    };
    (sender, Box::new(inbox))
}

fn lock<T>(queue: &Queue<T>) -> MutexGuard<'_, VecDeque<T>> {
    queue.lock().unwrap_or_else(PoisonError::into_inner)
}
