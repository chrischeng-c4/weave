//! What a call gets so that it can stop, and why it has no answer.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::driver::Driver;

/// Says to the function of the app that nobody waits for its answer.
///
/// Weave also drops the future of the function. The signal stops what the
/// future only waits for, such as a `fetch`. After an answer it does nothing.
#[derive(Clone, Default)]
pub struct Cancel(Rc<Inner>);

#[derive(Default)]
struct Inner {
    cancelled: Arc<AtomicBool>,
    /// There is an answer: the signal does nothing any more.
    answered: Cell<bool>,
    functions: RefCell<Vec<Box<dyn FnOnce()>>>,
    #[cfg(target_arch = "wasm32")]
    abort: std::cell::OnceCell<web_sys::AbortController>,
}

impl Cancel {
    /// Whether the call was cancelled.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.0.cancelled.load(Ordering::SeqCst)
    }

    /// Runs `f` at the cancel, or now when it was cancelled before. The
    /// functions run in the order in which they were added.
    pub fn on_cancel(&self, f: impl FnOnce() + 'static) {
        if self.is_cancelled() {
            f();
        } else if !self.0.answered.get() {
            self.0.functions.borrow_mut().push(Box::new(f));
        }
    }

    /// The same fact for another thread.
    #[must_use]
    pub fn flag(&self) -> CancelFlag {
        CancelFlag(Arc::clone(&self.0.cancelled))
    }

    /// The signal for a `fetch` of the browser. It is aborted by a function of
    /// [`on_cancel`](Self::on_cancel) that this call adds, so a function that
    /// was added before the first call of this one runs before the abort.
    ///
    /// # Panics
    ///
    /// When the browser cannot make an `AbortController`.
    #[cfg(target_arch = "wasm32")]
    #[must_use]
    pub fn abort_signal(&self) -> web_sys::AbortSignal {
        let controller = self.0.abort.get_or_init(|| {
            let controller =
                web_sys::AbortController::new().expect("the browser has `AbortController`");
            let abort = controller.clone();
            self.on_cancel(move || abort.abort());
            controller
        });
        controller.signal()
    }

    /// The flag first, then the functions, all of them also when one panics.
    /// It runs inside [`Driver::call`].
    pub(crate) fn cancel(&self, driver: &Driver) {
        self.0.cancelled.store(true, Ordering::SeqCst);
        let functions = self.0.functions.take();
        functions.into_iter().for_each(|f| driver.hold(f));
    }

    pub(crate) fn answered(&self) {
        self.0.answered.set(true);
        // Their drop is code of the app: it runs after the borrow.
        let functions = self.0.functions.take();
        drop(functions);
    }
}

/// Whether a call was cancelled, for a thread of a desktop app.
/// [`Cancel::flag`] makes it.
#[derive(Clone)]
pub struct CancelFlag(Arc<AtomicBool>);

impl CancelFlag {
    /// Whether the call was cancelled.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

/// Why there is no answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure<E> {
    /// The time limit passed. After a write, the server can still have done it.
    TimedOut,
    /// The error of the function.
    Failed(E),
}
