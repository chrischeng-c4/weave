//! `debounce`.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use crate::driver::{Driver, TimerKey};
use crate::handle::Handle;

/// A function that waits for the calls to stop. [`debounce`] makes it. It is
/// `Copy`, and after the end of its scope its functions do nothing.
pub struct Debounce<V>(Handle<Core<V>>);

impl<V> Clone for Debounce<V> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<V> Copy for Debounce<V> {}

struct Core<V> {
    driver: Driver,
    after: Duration,
    run: RefCell<Box<dyn FnMut(V)>>,
    value: RefCell<Option<V>>,
    timer: Cell<Option<TimerKey>>,
}

/// Runs `f` with the last value when no call came for `after`. The end of the
/// running scope drops a value that waits: call [`Debounce::flush`] before,
/// when the app must not lose it.
///
/// Make it in the body of an island, or in a scope of its own, not in an event
/// handler: outside a scope it stays as long as the page, also after
/// [`Debounce::cancel`].
pub fn debounce<V: 'static>(after: Duration, f: impl FnMut(V) + 'static) -> Debounce<V> {
    let handle = Handle::new();
    // Without a driver nothing is kept: `f` is dropped here.
    if let Some(driver) = Driver::current() {
        let core = Rc::new(Core {
            driver,
            after,
            run: RefCell::new(Box::new(f) as Box<dyn FnMut(V)>),
            value: RefCell::new(None),
            timer: Cell::new(None),
        });
        handle.keep(&core.driver, &core, Core::drop_value);
    }
    Debounce(handle)
}

impl<V: 'static> Core<V> {
    fn unschedule(&self) {
        if let Some(key) = self.timer.take() {
            self.driver.remove(key);
        }
    }

    fn drop_value(&self) {
        self.unschedule();
        // Its drop is code of the app: it runs after the borrow.
        let value = self.value.take();
        drop(value);
    }

    /// Runs the function with the value that waits. While the function runs, a
    /// new value goes on waiting.
    fn deliver(&self) {
        let Ok(mut run) = self.run.try_borrow_mut() else {
            return;
        };
        self.unschedule();
        let value = self.value.take();
        if let Some(value) = value {
            run(value);
        }
    }
}

impl<V: 'static> Debounce<V> {
    /// Keeps `value` in place of the one before, and waits again.
    pub fn call(self, value: V) {
        let Some(core) = self.0.get() else {
            return;
        };
        let before = core.value.replace(Some(value));
        core.unschedule();
        let due = core.driver.now().saturating_add(core.after);
        let timer = Rc::clone(&core);
        let key = core.driver.at(due, move || timer.deliver());
        core.timer.set(Some(key));
        // Its drop is code of the app, which can end the scope: it runs last.
        drop(before);
    }

    /// Runs the function now, when a value waits. From inside the function it
    /// does nothing.
    pub fn flush(self) {
        if let Some(core) = self.0.get() {
            core.driver.call(|| core.deliver());
        }
    }

    /// Drops the value that waits.
    pub fn cancel(self) {
        if let Some(core) = self.0.get() {
            core.drop_value();
        }
    }
}
