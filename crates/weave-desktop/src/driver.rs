//! The driver of an app: its timers, loads and writes (ADR 0028, decisions 42
//! to 46).

use std::cell::OnceCell;
use std::rc::Rc;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use weave_async::testing::{ClockHandle, ClockWake, TestClock};
use weave_async::{Driver, Host};
use weave_reactive::batch;

use crate::sender::Wake;

/// The driver of one app, and who gives it the time.
pub(crate) struct AppDriver {
    driver: Driver,
    time: Time,
}

enum Time {
    Real(Rc<Alarm>),
    /// The clock of a test, and the wake function that it calls.
    Test(ClockHandle, ClockWake),
}

impl AppDriver {
    /// Takes the test clock of the thread, or else makes a host.
    pub(crate) fn new(wake: &Wake) -> Self {
        if let Some(clock) = TestClock::current() {
            return Self {
                driver: clock.driver().clone(),
                time: Time::Test(clock.clone(), clock.on_wake(Arc::clone(wake))),
            };
        }
        let alarm = Rc::new(Alarm::new(Arc::clone(wake)));
        Self {
            driver: Driver::new(RealTime(Rc::clone(&alarm))),
            time: Time::Real(alarm),
        }
    }

    /// Runs code of the app with this driver.
    pub(crate) fn enter<R>(&self, f: impl FnOnce() -> R) -> R {
        self.driver.enter(f)
    }

    /// The same, in a batch. The batch is inside: a panic that the driver
    /// holds comes out after the readers ran.
    pub(crate) fn batch<R>(&self, f: impl FnOnce() -> R) -> R {
        self.enter(|| batch(f))
    }

    /// Runs what is ready and due. `false` when there was nothing.
    pub(crate) fn run(&self) -> bool {
        self.driver.run()
    }

    pub(crate) fn clock(&self) -> Option<&ClockHandle> {
        match &self.time {
            Time::Real(_) => None,
            Time::Test(clock, _) => Some(clock),
        }
    }
}

/// The end of the app, also when `setup` or a cleanup panics. It drops all that
/// the driver keeps, and ends the thread. Another app can still use a test
/// clock: then the last one drops the rest.
impl Drop for AppDriver {
    fn drop(&mut self) {
        match &self.time {
            Time::Real(alarm) => {
                alarm.end();
                self.driver.clear();
            }
            Time::Test(_, wake) => {
                if wake.is_last() {
                    self.driver.clear();
                }
            }
        }
    }
}

struct RealTime(Rc<Alarm>);

impl Host for RealTime {
    fn now(&self) -> Duration {
        self.0.start().elapsed()
    }

    fn wake_at(&self, due: Option<Duration>) {
        // A time that `Instant` cannot hold never comes.
        self.0
            .set(due.and_then(|due| self.0.start().checked_add(due)));
    }

    fn waker(&self) -> Arc<dyn Fn() + Send + Sync> {
        Arc::clone(&self.0.wake)
    }
}

/// Calls the wake function at a time, from a thread that sleeps until then.
struct Alarm {
    /// Set at the first use.
    start: OnceCell<Instant>,
    /// Set when the thread runs. An app without a timer needs none.
    thread: OnceCell<()>,
    shared: Arc<Shared>,
    wake: Wake,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    changed: Condvar,
}

#[derive(Default)]
struct State {
    due: Option<Instant>,
    ended: bool,
}

impl Alarm {
    fn new(wake: Wake) -> Self {
        Self {
            start: OnceCell::new(),
            thread: OnceCell::new(),
            shared: Arc::default(),
            wake,
        }
    }

    fn start(&self) -> Instant {
        *self.start.get_or_init(Instant::now)
    }

    fn set(&self, due: Option<Instant>) {
        self.shared.lock().due = due;
        if due.is_some() {
            self.thread.get_or_init(|| {
                let (shared, wake) = (Arc::clone(&self.shared), Arc::clone(&self.wake));
                thread::Builder::new()
                    .name("weave-timers".to_owned())
                    .spawn(move || shared.ring(&wake))
                    .expect("the system can start a thread for the timers");
            });
        }
        self.shared.changed.notify_one();
    }

    fn end(&self) {
        self.shared.lock().ended = true;
        self.shared.changed.notify_one();
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The thread. It calls `wake` one time for each time that was set.
    fn ring(&self, wake: &Wake) {
        let mut state = self.lock();
        while !state.ended {
            let Some(due) = state.due else {
                state = self
                    .changed
                    .wait(state)
                    .unwrap_or_else(PoisonError::into_inner);
                continue;
            };
            let left = due.saturating_duration_since(Instant::now());
            if left.is_zero() {
                state.due = None;
                // The UI thread must not wait for the wake function.
                drop(state);
                wake();
                state = self.lock();
            } else {
                state = self
                    .changed
                    .wait_timeout(state, left)
                    .unwrap_or_else(PoisonError::into_inner)
                    .0;
            }
        }
    }
}
