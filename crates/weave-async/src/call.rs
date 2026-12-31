//! One call of the function of the app, with its time limit.

use std::future::{Future, poll_fn};
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::{Context, Poll, Wake, Waker};
use std::time::Duration;

use crate::cancel::Cancel;
use crate::driver::{Driver, TimerKey};

/// The future of the function of an app.
pub(crate) type Answer<R> = Pin<Box<dyn Future<Output = R>>>;

/// A call that runs: its future and the timer of its limit.
pub(crate) struct Call {
    task: u64,
    limit: Option<TimerKey>,
    cancel: Cancel,
}

impl Call {
    /// Starts `function` at the next step of the driver. It has `limit` from
    /// now, and `Duration::MAX` is none. `done` gets the answer, or `None`
    /// when the limit passed, and is not run after a cancel.
    pub(crate) fn start<R: 'static>(
        driver: &Driver,
        limit: Duration,
        function: impl FnOnce(Cancel) -> Answer<R> + 'static,
        done: impl Fn(&Driver, Option<R>) + Clone + 'static,
    ) -> Self {
        let cancel = Cancel::default();
        let deadline = (limit != Duration::MAX).then(|| driver.now().saturating_add(limit));
        let limit = deadline.map(|due| {
            let (done, host) = (done.clone(), driver.clone());
            driver.at(due, move || done(&host, None))
        });
        let (signal, host) = (cancel.clone(), driver.clone());
        let task = driver.spawn(async move {
            let future = function(signal.clone());
            let answer = within(future, deadline, &host).await;
            if !signal.is_cancelled() {
                done(&host, answer);
            }
        });
        Self {
            task,
            limit,
            cancel,
        }
    }

    /// Like [`Call::start`], but calls `function` now, as a callback: with this
    /// driver, in a batch, outside any scope and with no reader. Only its
    /// future is polled at the next step. A panic of `function` leaves nothing
    /// behind: no timer and no future. `function` is not kept, so it needs no
    /// `'static`.
    pub(crate) fn start_now<R: 'static>(
        driver: &Driver,
        limit: Duration,
        function: impl FnOnce(Cancel) -> Answer<R>,
        done: impl Fn(&Driver, Option<R>) + Clone + 'static,
    ) -> Self {
        let cancel = Cancel::default();
        let deadline = (limit != Duration::MAX).then(|| driver.now().saturating_add(limit));
        let future = driver.call(|| function(cancel.clone()));
        let limit = deadline.map(|due| {
            let (done, host) = (done.clone(), driver.clone());
            driver.at(due, move || done(&host, None))
        });
        let (signal, host) = (cancel.clone(), driver.clone());
        let task = driver.spawn(async move {
            let answer = within(future, deadline, &host).await;
            if !signal.is_cancelled() {
                done(&host, answer);
            }
        });
        Self {
            task,
            limit,
            cancel,
        }
    }

    /// The call is over: with an answer, or because nobody waits for it. Code
    /// of the app can run here.
    pub(crate) fn end(self, driver: &Driver, answered: bool) {
        if let Some(limit) = self.limit {
            driver.remove(limit);
        }
        driver.call(|| {
            if answered {
                self.cancel.answered();
            } else {
                self.cancel.cancel();
            }
            driver.cancel(self.task);
        });
    }
}

/// Notes that a future was woken while it was polled.
struct Watch {
    woken: AtomicBool,
    waker: Waker,
}

impl Wake for Watch {
    fn wake(self: Arc<Self>) {
        self.woken.store(true, Ordering::SeqCst);
        self.waker.wake_by_ref();
    }
}

/// The answer of `future`, or `None` when the future woke itself at or after
/// `deadline`. Such a future is always ready first, so the timer of the limit
/// would never run (ADR 0028, decision 43). Only the waker of this poll is
/// watched: a future that keeps an older waker and calls it, or two futures
/// that wake each other, are not found.
async fn within<R>(
    mut future: Answer<R>,
    deadline: Option<Duration>,
    driver: &Driver,
) -> Option<R> {
    poll_fn(move |cx| {
        let watch = Arc::new(Watch {
            woken: AtomicBool::new(false),
            waker: cx.waker().clone(),
        });
        let waker = Waker::from(Arc::clone(&watch));
        let polled = future.as_mut().poll(&mut Context::from_waker(&waker));
        let over = || deadline.is_some_and(|due| driver.now() >= due);
        match polled {
            Poll::Ready(answer) => Poll::Ready(Some(answer)),
            Poll::Pending if watch.woken.load(Ordering::SeqCst) && over() => Poll::Ready(None),
            Poll::Pending => Poll::Pending,
        }
    })
    .await
}
