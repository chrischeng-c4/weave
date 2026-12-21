//! For native tests: a clock that moves only when the test says so.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use crate::driver::{Current, Driver, Host};
use crate::handle;

/// The steps that the clock takes at one time before it panics.
const STEPS_AT_ONE_TIME: u32 = 100_000;

/// The host of a test: it asks for no run, because the test says when.
struct Time(Rc<Cell<Duration>>);

impl Host for Time {
    fn now(&self) -> Duration {
        self.0.get()
    }

    fn wake_at(&self, _: Option<Duration>) {}

    fn waker(&self) -> Arc<dyn Fn() + Send + Sync> {
        Arc::new(|| {})
    }
}

/// The time of a native test. While it lives, its driver is the one of the
/// thread. Its drop drops the timers and futures that are left.
pub struct TestClock {
    driver: Driver,
    now: Rc<Cell<Duration>>,
    current: Option<Current>,
}

impl TestClock {
    /// Sets the clock of the thread.
    pub fn install() -> Self {
        let now = Rc::<Cell<Duration>>::default();
        let driver = Driver::new(Time(Rc::clone(&now)));
        Self {
            current: Some(Current::set(driver.clone())),
            driver,
            now,
        }
    }

    /// Lets time pass. The timers run in the order in which they are due, and
    /// a timer that a timer sets runs too when it is due.
    ///
    /// # Panics
    ///
    /// After 100,000 steps at one time: a timer of zero that sets itself again,
    /// or a future that always wakes itself, would hold the test for ever. A
    /// panic of a timer or a future also comes out here. A call from inside a
    /// timer or a future of this clock panics too.
    pub fn advance(&self, by: Duration) {
        assert!(
            !self.driver.is_running(),
            "the test clock cannot advance from inside its own timer or future"
        );
        let end = self.now.get().saturating_add(by);
        let _run = self.driver.begin(self.now.get());
        let mut steps = 0;
        loop {
            if self.driver.step() {
                steps += 1;
                assert!(
                    steps <= STEPS_AT_ONE_TIME,
                    "the test clock took 100000 steps at one time: a timer of zero \
                     or a future starts again without an end"
                );
                continue;
            }
            let Some(due) = self.driver.next_due().filter(|due| *due <= end) else {
                break;
            };
            steps = 0;
            self.now.set(due);
            self.driver.set_time(due);
        }
        self.now.set(end);
    }

    /// Runs what is due now.
    pub fn run_due(&self) {
        self.advance(Duration::ZERO);
    }
}

impl Drop for TestClock {
    fn drop(&mut self) {
        // The clock is not the one of the thread any more when the code of the
        // app is dropped: it cannot add to what goes away.
        self.current = None;
        // A timer and a future that still wait hold the driver itself.
        self.driver.clear();
    }
}

/// The number of timers, futures and handles that are kept, to check that
/// nothing is left. It counts the handles of the thread, and the timers and
/// futures of its driver.
#[must_use]
pub fn kept() -> usize {
    handle::kept() + Driver::current().map_or(0, |driver| driver.kept())
}
