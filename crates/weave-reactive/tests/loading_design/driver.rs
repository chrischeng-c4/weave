//! Time and tasks of one thread. The driver is the same on each platform; only
//! the clock behind it differs. This sketch has the test clock only.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::marker::PhantomData;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll, Wake, Waker};
use std::time::Duration;

use weave_reactive::{batch, on_cleanup};

pub type LocalFuture<R> = Pin<Box<dyn Future<Output = R>>>;

/// When a timer is due, and its number: at one instant the older one runs first.
pub type TimerKey = (Duration, u64);

type Ready = Arc<Mutex<Vec<u64>>>;

#[derive(Default)]
pub struct Driver {
    now: Cell<Duration>,
    next: Cell<u64>,
    timers: RefCell<BTreeMap<TimerKey, Box<dyn FnOnce()>>>,
    /// `None` while the task runs.
    tasks: RefCell<HashMap<u64, Option<LocalFuture<()>>>>,
    ready: Ready,
}

struct TaskWaker {
    id: u64,
    ready: Ready,
}

impl Wake for TaskWaker {
    fn wake(self: Arc<Self>) {
        // A real host is also asked to run the driver here.
        lock(&self.ready).push(self.id);
    }
}

fn lock(ready: &Ready) -> std::sync::MutexGuard<'_, Vec<u64>> {
    ready.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Driver {
    fn number(&self) -> u64 {
        self.next.set(self.next.get() + 1);
        self.next.get()
    }

    pub fn now(&self) -> Duration {
        self.now.get()
    }

    pub fn at(&self, after: Duration, run: impl FnOnce() + 'static) -> TimerKey {
        let key = (self.now().saturating_add(after), self.number());
        self.timers.borrow_mut().insert(key, Box::new(run));
        key
    }

    pub fn remove(&self, key: TimerKey) {
        // The closure is code of the app: it is dropped after the borrow.
        let old = self.timers.borrow_mut().remove(&key);
        drop(old);
    }

    pub fn spawn(&self, future: impl Future<Output = ()> + 'static) -> u64 {
        let id = self.number();
        self.tasks.borrow_mut().insert(id, Some(Box::pin(future)));
        lock(&self.ready).push(id);
        id
    }

    /// Drops the future. When it runs now, it is dropped at its next `await`.
    pub fn cancel(&self, task: u64) {
        let old = self.tasks.borrow_mut().remove(&task);
        drop(old);
    }

    /// Polls the tasks that were woken, until none is left.
    fn run_ready(&self) {
        loop {
            // One at a time: after a panic in one, the others still wait here.
            let id = {
                let mut ready = lock(&self.ready);
                if ready.is_empty() {
                    return;
                }
                ready.remove(0)
            };
            self.poll(id);
        }
    }

    fn poll(&self, id: u64) {
        let taken = self.tasks.borrow_mut().get_mut(&id).and_then(Option::take);
        let Some(mut future) = taken else {
            return;
        };
        let waker = Waker::from(Arc::new(TaskWaker {
            id,
            ready: Arc::clone(&self.ready),
        }));
        let polled = batch(|| future.as_mut().poll(&mut Context::from_waker(&waker)));
        let mut tasks = self.tasks.borrow_mut();
        match (polled, tasks.get_mut(&id)) {
            (Poll::Pending, Some(slot)) => *slot = Some(future),
            _ => {
                tasks.remove(&id);
                drop(tasks);
                drop(future);
            }
        }
    }

    /// Runs what is ready, then each timer that is due up to `end`, in order.
    fn run_until(&self, end: Duration) {
        loop {
            self.run_ready();
            let next = {
                let mut timers = self.timers.borrow_mut();
                let due = timers.first_key_value().map(|(key, _)| *key);
                due.filter(|(at, _)| *at <= end)
                    .and_then(|key| Some((key.0, timers.remove(&key)?)))
            };
            let Some((at, run)) = next else {
                self.now.set(end);
                return;
            };
            self.now.set(at.max(self.now()));
            batch(run);
        }
    }
}

thread_local! {
    static CURRENT: RefCell<Option<Rc<Driver>>> = const { RefCell::new(None) };
    static HANDLES: RefCell<HashMap<u64, Rc<dyn Any>>> = RefCell::default();
    static NEXT: Cell<u64> = const { Cell::new(0) };
}

/// `None` on a server and in a native test without a clock: nothing runs then.
pub fn current() -> Option<Rc<Driver>> {
    CURRENT.with_borrow(Clone::clone)
}

/// The time of a native test. It moves only when the test says so.
pub struct TestClock {
    driver: Rc<Driver>,
    previous: Option<Rc<Driver>>,
}

impl TestClock {
    pub fn install() -> Self {
        let driver = Rc::<Driver>::default();
        let previous = CURRENT.replace(Some(Rc::clone(&driver)));
        Self { driver, previous }
    }

    /// Lets time pass. The timers run in the order in which they are due, and
    /// a timer that a timer sets runs too when it is due.
    pub fn advance(&self, by: Duration) {
        self.driver.run_until(self.driver.now() + by);
    }

    /// Runs what is due now.
    pub fn run_due(&self) {
        self.advance(Duration::ZERO);
    }
}

impl Drop for TestClock {
    fn drop(&mut self) {
        CURRENT.set(self.previous.take());
        // A timer and a write that still wait hold the driver itself.
        let timers = self.driver.timers.take();
        let tasks = self.driver.tasks.take();
        drop((timers, tasks));
    }
}

/// A `Copy` handle to a value that the running scope owns. After the end of
/// the scope it finds nothing, so a late call does nothing.
pub struct Handle<C> {
    id: u64,
    ty: PhantomData<fn() -> C>,
}

impl<C> Clone for Handle<C> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<C> Copy for Handle<C> {}

impl<C: 'static> Handle<C> {
    /// `end` runs when the scope ends. Without a driver nothing is kept: a
    /// server has no use for the value, and no scope may ever end there.
    /// The second value says whether a scope owns it.
    pub fn new(value: Rc<C>, end: impl FnOnce(&Rc<C>) + 'static) -> (Self, bool) {
        let id = NEXT.get() + 1;
        NEXT.set(id);
        let handle = Self {
            id,
            ty: PhantomData,
        };
        if current().is_none() {
            return (handle, false);
        }
        HANDLES.with_borrow_mut(|handles| handles.insert(id, value));
        // Outside a scope, `on_cleanup` drops its function at once.
        let owned = Rc::new(());
        let held = Rc::downgrade(&owned);
        on_cleanup(move || {
            drop(owned);
            let value = handle.get();
            let old = HANDLES.with_borrow_mut(|handles| handles.remove(&id));
            drop(old);
            if let Some(value) = value {
                end(&value);
            }
        });
        (handle, held.strong_count() > 0)
    }

    /// Forgets the value before the end of a scope.
    pub fn release(self) {
        let old = HANDLES.with_borrow_mut(|handles| handles.remove(&self.id));
        drop(old);
    }

    pub fn get(self) -> Option<Rc<C>> {
        let found = HANDLES.with_borrow(|handles| handles.get(&self.id).cloned())?;
        found.downcast().ok()
    }
}
