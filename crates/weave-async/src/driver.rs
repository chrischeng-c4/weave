//! The timers and futures of one thread.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::future::Future;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::pin::Pin;
use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, Wake, Waker};
use std::time::Duration;

use weave_reactive::{batch, detached};

use crate::handle;

#[cfg(target_arch = "wasm32")]
mod browser;

/// What a platform gives the driver.
pub trait Host {
    /// The time since any fixed point. It never goes back.
    fn now(&self) -> Duration;
    /// Run the driver at this time. A new call replaces the last one. A time
    /// that is not later than now means a run as soon as the platform had its
    /// own turn.
    fn wake_at(&self, due: Option<Duration>);
    /// Asks for a run of the driver soon, from any thread.
    fn waker(&self) -> Arc<dyn Fn() + Send + Sync>;
}

/// When a timer is due, and its number: at one time the older one runs first.
pub(crate) type TimerKey = (Duration, u64);

type LocalFuture = Pin<Box<dyn Future<Output = ()>>>;

/// The steps that one run on a host takes at most.
const STEPS_OF_A_RUN: usize = 1000;

/// The timers and futures of one host. A clone is the same driver.
#[derive(Clone)]
pub struct Driver(Rc<Inner>);

struct Inner {
    host: Box<dyn Host>,
    timers: RefCell<BTreeMap<TimerKey, Box<dyn FnOnce()>>>,
    /// `None` while the future runs.
    tasks: RefCell<HashMap<u64, Option<LocalFuture>>>,
    queue: Arc<Queue>,
    next: Cell<u64>,
    /// The time of the run that goes on.
    running: Cell<Option<Duration>>,
    /// The time of the last call of `wake_at`.
    armed: Cell<Option<Duration>>,
    /// The calls of [`Driver::finishing`] that go on, one inside the other.
    depth: Cell<u32>,
    /// The first panic that waits for the end of the outer one.
    panic: Cell<Option<Box<dyn Any + Send>>>,
}

/// The part that a waker of another thread reaches.
struct Queue {
    state: Mutex<QueueState>,
    ask: Arc<dyn Fn() + Send + Sync>,
}

#[derive(Default)]
struct QueueState {
    /// The futures to poll, in the order of their wakes.
    ready: VecDeque<u64>,
    /// The same ones, so that each is there once.
    queued: HashSet<u64>,
    running: bool,
}

impl QueueState {
    fn pop(&mut self) -> Option<u64> {
        let task = self.ready.pop_front()?;
        self.queued.remove(&task);
        Some(task)
    }
}

impl Queue {
    fn lock(&self) -> MutexGuard<'_, QueueState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Adds a future to poll. During a run nobody is asked: the run takes it,
    /// or asks at its end.
    fn push(&self, task: u64) {
        let running = {
            let mut state = self.lock();
            if state.queued.insert(task) {
                state.ready.push_back(task);
            }
            state.running
        };
        if !running {
            (self.ask)();
        }
    }
}

struct TaskWaker {
    task: u64,
    queue: Arc<Queue>,
}

impl Wake for TaskWaker {
    fn wake(self: Arc<Self>) {
        self.queue.push(self.task);
    }
}

thread_local! {
    /// The drivers that are set, the newest last: it is the one of the thread.
    static CURRENT: RefCell<Vec<Driver>> = const { RefCell::new(Vec::new()) };
}

/// The driver of the thread until it is dropped. A drop removes its own entry,
/// so the order of the drops does not matter.
pub(crate) struct Current(Driver);

impl Current {
    pub(crate) fn set(driver: Driver) -> Self {
        CURRENT.with_borrow_mut(|set| set.push(driver.clone()));
        Self(driver)
    }
}

impl Drop for Current {
    fn drop(&mut self) {
        let old = CURRENT.with_borrow_mut(|set| {
            let at = set.iter().rposition(|driver| driver.is(&self.0));
            at.map(|at| set.remove(at))
        });
        drop(old);
    }
}

/// No driver is set for the thread until this is dropped.
struct Unset(Vec<Driver>);

impl Unset {
    fn new() -> Self {
        Self(CURRENT.take())
    }
}

impl Drop for Unset {
    fn drop(&mut self) {
        let set = std::mem::take(&mut self.0);
        CURRENT.with_borrow_mut(|now| {
            now.splice(0..0, set);
        });
    }
}

/// One run. It ends when this is dropped, also by a panic.
pub(crate) struct Run(Driver);

impl Drop for Run {
    fn drop(&mut self) {
        let inner = &self.0.0;
        let now = inner.running.take();
        let waits = {
            let mut state = inner.queue.lock();
            state.running = false;
            !state.ready.is_empty()
        };
        // A future that is still ready is due at once.
        self.0.arm(if waits { now } else { self.0.next_due() });
    }
}

impl Driver {
    /// A driver with no timer and no future.
    pub fn new(host: impl Host + 'static) -> Self {
        let queue = Arc::new(Queue {
            state: Mutex::default(),
            ask: host.waker(),
        });
        Self(Rc::new(Inner {
            host: Box::new(host),
            timers: RefCell::default(),
            tasks: RefCell::default(),
            queue,
            next: Cell::new(0),
            running: Cell::new(None),
            armed: Cell::new(None),
            depth: Cell::new(0),
            panic: Cell::new(None),
        }))
    }

    /// Makes this the driver of the thread while `f` runs. A timer that `f`
    /// makes keeps it.
    ///
    /// A panic of `on_done` or of a function of `on_cancel` inside `f` goes on
    /// after `f`. So a host that has a `batch` of its own puts it into `f`: a
    /// batch that a panic leaves forgets the effects that are due.
    pub fn enter<R>(&self, f: impl FnOnce() -> R) -> R {
        self.finishing(|| {
            let _current = Current::set(self.clone());
            f()
        })
    }

    /// One run of the host: it polls the futures that are ready, runs one
    /// timer that is due, and starts again. It reads the time once. After 1,000
    /// steps it stops and asks the host for another run. A call during a run
    /// does nothing.
    ///
    /// `false` when nothing was ready or due.
    pub fn run(&self) -> bool {
        if self.is_running() {
            return false;
        }
        let _run = self.begin(self.0.host.now());
        for step in 0..STEPS_OF_A_RUN {
            if !self.step() {
                return step > 0;
            }
        }
        true
    }

    /// The driver of the thread. In the browser the one of the page is there
    /// from the start. `None` on a server and in a native test without a
    /// clock: nothing runs then.
    pub(crate) fn current() -> Option<Self> {
        let set = CURRENT.with_borrow(|set| set.last().cloned());
        #[cfg(target_arch = "wasm32")]
        return set.or_else(browser::driver);
        #[cfg(not(target_arch = "wasm32"))]
        set
    }

    /// The time, which stands still during a run.
    pub(crate) fn now(&self) -> Duration {
        self.0.running.get().unwrap_or_else(|| self.0.host.now())
    }

    pub(crate) fn is_running(&self) -> bool {
        self.0.running.get().is_some()
    }

    /// Starts a run. There is one at a time: see [`Driver::is_running`].
    pub(crate) fn begin(&self, now: Duration) -> Run {
        self.0.queue.lock().running = true;
        self.0.running.set(Some(now));
        Run(self.clone())
    }

    /// Moves the time of the run that goes on.
    pub(crate) fn set_time(&self, now: Duration) {
        self.0.running.set(Some(now));
    }

    /// Polls one future that is ready, or else runs one timer that is due.
    /// `false` when there is neither.
    pub(crate) fn step(&self) -> bool {
        loop {
            // One at a time: after a panic in one, the others still wait here.
            let task = self.0.queue.lock().pop();
            let Some(task) = task else {
                break;
            };
            if self.poll(task) {
                return true;
            }
        }
        let now = self.now();
        let due = {
            let mut timers = self.0.timers.borrow_mut();
            let first = timers.first_entry().filter(|timer| timer.key().0 <= now);
            first.map(std::collections::btree_map::OccupiedEntry::remove)
        };
        let Some(run) = due else {
            return false;
        };
        self.call(run);
        true
    }

    /// `false` for a future that is gone.
    fn poll(&self, task: u64) -> bool {
        let taken = self
            .0
            .tasks
            .borrow_mut()
            .get_mut(&task)
            .and_then(Option::take);
        let Some(mut future) = taken else {
            return false;
        };
        let waker = Waker::from(Arc::new(TaskWaker {
            task,
            queue: Arc::clone(&self.0.queue),
        }));
        let polled = catch_unwind(AssertUnwindSafe(|| {
            let mut context = Context::from_waker(&waker);
            self.call(|| future.as_mut().poll(&mut context))
        }));
        // A future that goes away holds code of the app: it is dropped as a
        // callback runs.
        match polled {
            Ok(Poll::Pending) => {
                // It can have cancelled itself: it is then dropped here,
                // after the borrow.
                let cancelled = match self.0.tasks.borrow_mut().get_mut(&task) {
                    Some(slot) => {
                        *slot = Some(future);
                        None
                    }
                    None => Some(future),
                };
                self.call(|| drop(cancelled));
            }
            Ok(Poll::Ready(())) => {
                self.cancel(task);
                self.call(|| drop(future));
            }
            Err(panic) => {
                self.cancel(task);
                self.call(|| drop(future));
                resume_unwind(panic);
            }
        }
        true
    }

    /// Runs code of the app as a callback: in a batch, with this driver,
    /// outside any scope and with no reader.
    pub(crate) fn call<R>(&self, f: impl FnOnce() -> R) -> R {
        self.enter(|| detached(|| batch(f)))
    }

    /// Runs `f` to its end before a panic that [`Driver::hold`] kept goes on.
    /// Inside another one, the outer one lets it go on.
    pub(crate) fn finishing<R>(&self, f: impl FnOnce() -> R) -> R {
        struct Depth<'a>(&'a Inner);
        impl Drop for Depth<'_> {
            fn drop(&mut self) {
                self.0.depth.set(self.0.depth.get() - 1);
                // The panic of `f` itself takes the place of one that waits.
                if self.0.depth.get() == 0 && std::thread::panicking() {
                    drop(self.0.panic.take());
                }
            }
        }
        self.0.depth.set(self.0.depth.get() + 1);
        let depth = Depth(&self.0);
        let result = f();
        drop(depth);
        if self.0.depth.get() == 0
            && let Some(panic) = self.0.panic.take()
        {
            resume_unwind(panic);
        }
        result
    }

    /// Runs code of the app inside [`Driver::finishing`]. A panic waits for
    /// its end, and so for the end of the batch of [`Driver::call`]: a batch
    /// that a panic leaves forgets the effects that are due, and a reader
    /// would keep an old state.
    pub(crate) fn hold(&self, f: impl FnOnce()) {
        if let Err(panic) = catch_unwind(AssertUnwindSafe(f)) {
            let first = self.0.panic.take().unwrap_or(panic);
            self.0.panic.set(Some(first));
        }
    }

    fn number(&self) -> u64 {
        self.0.next.set(self.0.next.get() + 1);
        self.0.next.get()
    }

    /// Whether a future waits for its poll.
    pub(crate) fn is_ready(&self) -> bool {
        !self.0.queue.lock().ready.is_empty()
    }

    pub(crate) fn next_due(&self) -> Option<Duration> {
        self.0.timers.borrow().keys().next().map(|key| key.0)
    }

    fn arm(&self, due: Option<Duration>) {
        self.0.armed.set(due);
        self.0.host.wake_at(due);
    }

    /// Outside a run the host hears of a new next due time. A run tells it at
    /// its end. While a future is ready, a run is asked for already, and a
    /// later time must not take its place.
    fn rearm(&self) {
        if self.is_running() || self.is_ready() {
            return;
        }
        let due = self.next_due();
        if due != self.0.armed.get() {
            self.arm(due);
        }
    }

    pub(crate) fn at(&self, due: Duration, run: impl FnOnce() + 'static) -> TimerKey {
        let key = (due, self.number());
        self.0.timers.borrow_mut().insert(key, Box::new(run));
        self.rearm();
        key
    }

    pub(crate) fn remove(&self, key: TimerKey) {
        // The closure holds code of the app: it is dropped after the borrow.
        let old = self.0.timers.borrow_mut().remove(&key);
        drop(old);
        self.rearm();
    }

    /// Polls `future` from the next step on.
    pub(crate) fn spawn(&self, future: impl Future<Output = ()> + 'static) -> u64 {
        let task = self.number();
        self.0
            .tasks
            .borrow_mut()
            .insert(task, Some(Box::pin(future)));
        self.0.queue.push(task);
        task
    }

    /// Drops the future. When it runs now, it is dropped after this poll.
    pub(crate) fn cancel(&self, task: u64) {
        let old = self.0.tasks.borrow_mut().remove(&task);
        drop(old);
    }

    /// The number of timers and futures.
    pub(crate) fn kept(&self) -> usize {
        self.0.timers.borrow().len() + self.0.tasks.borrow().len()
    }

    /// Drops all timers, loads and running writes: the end of an app. A driver
    /// that keeps a timer is not freed without it.
    ///
    /// It works in a batch, outside any scope and with no reader. No driver is
    /// set meanwhile: the code of the app that is dropped here cannot add to
    /// one. In the browser the driver of the page is always there, and is not
    /// one that a host clears.
    pub fn clear(&self) {
        let _unset = Unset::new();
        detached(|| {
            batch(|| {
                let timers = self.0.timers.take();
                let tasks = self.0.tasks.take();
                handle::release_all(self);
                drop((timers, tasks));
            });
        });
        // The futures that were ready are gone.
        let mut state = self.0.queue.lock();
        state.ready.clear();
        state.queued.clear();
        drop(state);
        self.rearm();
    }

    pub(crate) fn is(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

#[cfg(test)]
mod tests;
