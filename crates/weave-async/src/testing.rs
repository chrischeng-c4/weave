//! For native tests: a clock that moves only when the test says so, and calls
//! that the test answers.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::future::{Future, poll_fn};
use std::pin::Pin;
use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Poll, Waker};
use std::time::Duration;

use crate::cancel::Cancel;
use crate::driver::{Current, Driver, Host};
use crate::handle;

/// The steps that the clock takes at one time before it panics.
const STEPS_AT_ONE_TIME: u32 = 100_000;

type WakeFn = Arc<dyn Fn() + Send + Sync>;

/// The wake functions of the apps that use a clock, with a number for each.
#[derive(Default)]
struct Wakes(Mutex<Vec<(u64, WakeFn)>>);

impl Wakes {
    fn lock(&self) -> MutexGuard<'_, Vec<(u64, WakeFn)>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn call(&self) {
        let wakes = self.lock().clone();
        for (_, wake) in wakes {
            wake();
        }
    }
}

/// The host of a test: the test says when a time comes. It tells the apps that
/// use it only what is ready or due now.
struct Time {
    now: Rc<Cell<Duration>>,
    wakes: Arc<Wakes>,
}

impl Host for Time {
    fn now(&self) -> Duration {
        self.now.get()
    }

    fn wake_at(&self, due: Option<Duration>) {
        if due.is_some_and(|due| due <= self.now.get()) {
            self.wakes.call();
        }
    }

    fn waker(&self) -> Arc<dyn Fn() + Send + Sync> {
        let wakes = Arc::clone(&self.wakes);
        Arc::new(move || wakes.call())
    }
}

thread_local! {
    /// The clocks that are installed, the newest last.
    static CLOCKS: RefCell<Vec<ClockHandle>> = const { RefCell::new(Vec::new()) };
}

/// A [`TestClock`] for the host of an app, such as `WeaveApp` of
/// `weave-desktop`. A test does not need it.
#[derive(Clone)]
pub struct ClockHandle {
    driver: Driver,
    now: Rc<Cell<Duration>>,
    wakes: Arc<Wakes>,
}

impl ClockHandle {
    /// The driver that has the time of the clock.
    #[must_use]
    pub fn driver(&self) -> &Driver {
        &self.driver
    }

    /// The time of the clock.
    #[must_use]
    pub fn now(&self) -> Duration {
        self.now.get()
    }

    /// Moves the clock, and runs nothing.
    pub fn set(&self, now: Duration) {
        self.now.set(now);
    }

    /// When the next timer is due.
    #[must_use]
    pub fn next_due(&self) -> Option<Duration> {
        self.driver.next_due()
    }

    /// Whether a run of the driver has something to do now.
    #[must_use]
    pub fn is_due(&self) -> bool {
        self.driver.is_ready() || self.next_due().is_some_and(|due| due <= self.now())
    }

    /// Calls `wake` when a future is ready or a timer is due at once, also
    /// from another thread, until the [`ClockWake`] is dropped.
    #[must_use = "the clock forgets `wake` when this is dropped"]
    pub fn on_wake(&self, wake: Arc<dyn Fn() + Send + Sync>) -> ClockWake {
        let mut wakes = self.wakes.lock();
        let number = wakes.last().map_or(0, |last| last.0 + 1);
        wakes.push((number, wake));
        ClockWake {
            wakes: Arc::clone(&self.wakes),
            number,
        }
    }
}

/// Keeps the function of [`ClockHandle::on_wake`].
pub struct ClockWake {
    wakes: Arc<Wakes>,
    number: u64,
}

impl ClockWake {
    /// Whether no other function is kept.
    #[must_use]
    pub fn is_last(&self) -> bool {
        self.wakes.lock().len() == 1
    }
}

impl Drop for ClockWake {
    fn drop(&mut self) {
        let old = {
            let mut wakes = self.wakes.lock();
            let at = wakes.iter().position(|wake| wake.0 == self.number);
            at.map(|at| wakes.remove(at))
        };
        drop(old);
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
        let wakes = Arc::<Wakes>::default();
        let driver = Driver::new(Time {
            now: Rc::clone(&now),
            wakes: Arc::clone(&wakes),
        });
        let handle = ClockHandle {
            driver: driver.clone(),
            now: Rc::clone(&now),
            wakes,
        };
        CLOCKS.with_borrow_mut(|clocks| clocks.push(handle));
        Self {
            current: Some(Current::set(driver.clone())),
            driver,
            now,
        }
    }

    /// The newest clock of the thread, for the host of an app.
    #[must_use]
    pub fn current() -> Option<ClockHandle> {
        CLOCKS.with_borrow(|clocks| clocks.last().cloned())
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
        let old = CLOCKS.with_borrow_mut(|clocks| {
            let at = clocks
                .iter()
                .position(|clock| clock.driver.is(&self.driver));
            at.map(|at| clocks.remove(at))
        });
        drop(old);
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

/// The answer of one call, and the waker of the future that waits for it.
type Slot<R> = Rc<RefCell<(Option<R>, Option<Waker>)>>;

/// A call of the function of [`Calls`] that waits for its answer.
pub struct Call<I, R> {
    /// What the function got.
    pub input: I,
    /// The cancel signal that the function got.
    pub cancel: Cancel,
    answer: Slot<R>,
}

impl<I, R> Call<I, R> {
    /// Gives the answer. The clock delivers it at its next step. After a
    /// cancel nobody gets it.
    pub fn answer(self, result: R) {
        let waker = {
            let mut answer = self.answer.borrow_mut();
            answer.0 = Some(result);
            answer.1.take()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }
}

/// A function for a load or a write in a test: the test holds each call and
/// answers it, in any order.
pub struct Calls<I, R>(Rc<RefCell<VecDeque<Call<I, R>>>>);

impl<I, R> Clone for Calls<I, R> {
    fn clone(&self) -> Self {
        Self(Rc::clone(&self.0))
    }
}

impl<I, R> Default for Calls<I, R> {
    fn default() -> Self {
        Self(Rc::default())
    }
}

impl<I: 'static, R: 'static> Calls<I, R> {
    /// No call yet.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The function to give to a load or a write.
    pub fn function(&self) -> impl Fn(I, Cancel) -> Pin<Box<dyn Future<Output = R>>> + use<I, R> {
        let calls = Rc::clone(&self.0);
        move |input, cancel| {
            let answer = Slot::<R>::default();
            let waits = Rc::clone(&answer);
            calls.borrow_mut().push_back(Call {
                input,
                cancel,
                answer,
            });
            Box::pin(poll_fn(move |cx| {
                let mut waits = waits.borrow_mut();
                if let Some(result) = waits.0.take() {
                    return Poll::Ready(result);
                }
                waits.1 = Some(cx.waker().clone());
                Poll::Pending
            }))
        }
    }

    /// The oldest call that the test did not take yet.
    #[allow(clippy::should_implement_trait)]
    #[must_use]
    pub fn next(&self) -> Option<Call<I, R>> {
        self.0.borrow_mut().pop_front()
    }
}
