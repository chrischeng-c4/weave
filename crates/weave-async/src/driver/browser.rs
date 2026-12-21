//! The host of the browser (ADR 0028, decisions 41 to 43).

use std::cell::{Cell, OnceCell};
use std::sync::Arc;
use std::time::Duration;

use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use wasm_bindgen_futures::spawn_local;
use web_sys::{Performance, Window};

use super::{Driver, Host};

thread_local! {
    /// The driver of the page. It is made at its first use and never released:
    /// the end of a scope removes the timers of that scope, and then no
    /// `setTimeout` is left for them.
    static DRIVER: OnceCell<Option<Driver>> = const { OnceCell::new() };
}

/// `None` without a window, as in a worker: nothing runs there.
pub(super) fn driver() -> Option<Driver> {
    DRIVER.with(|driver| {
        driver
            .get_or_init(|| Browser::new().map(Driver::new))
            .clone()
    })
}

fn run() {
    if let Some(driver) = driver() {
        driver.run();
    }
}

struct Browser {
    window: Window,
    performance: Performance,
    /// What each `setTimeout` calls.
    run: Closure<dyn FnMut()>,
    /// The last `setTimeout`.
    timeout: Cell<Option<i32>>,
}

impl Browser {
    fn new() -> Option<Self> {
        let window = web_sys::window()?;
        let performance = window.performance()?;
        Some(Self {
            window,
            performance,
            run: Closure::new(run),
            timeout: Cell::new(None),
        })
    }
}

impl Host for Browser {
    fn now(&self) -> Duration {
        // `performance.now` is in milliseconds.
        Duration::from_micros((self.performance.now() * 1000.0).round() as u64)
    }

    fn wake_at(&self, due: Option<Duration>) {
        if let Some(timeout) = self.timeout.take() {
            self.window.clear_timeout_with_handle(timeout);
        }
        let Some(due) = due else {
            return;
        };
        // Rounded up, so that the run is not early. A time that is longer than
        // `setTimeout` can take is split: the run finds nothing due, and asks
        // again.
        let left = due.saturating_sub(self.now()).as_nanos();
        let delay = i32::try_from(left.div_ceil(1_000_000)).unwrap_or(i32::MAX);
        let timeout = self
            .window
            .set_timeout_with_callback_and_timeout_and_arguments_0(
                self.run.as_ref().unchecked_ref(),
                delay,
            );
        self.timeout.set(timeout.ok());
    }

    fn waker(&self) -> Arc<dyn Fn() + Send + Sync> {
        // A task of `spawn_local` starts in a microtask.
        Arc::new(|| spawn_local(async { run() }))
    }
}
