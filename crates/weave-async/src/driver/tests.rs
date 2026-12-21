//! The futures of the driver. Only this crate can make them: an app gets them
//! from `load` and `write`.

use std::cell::{Cell, RefCell};
use std::future::{Future, poll_fn};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::task::{Poll, Waker};
use std::time::Duration;

use weave_reactive::{effect, scope, signal};

use super::{Driver, Host};
use crate::testing::{TestClock, kept};
use crate::timeout;

const fn secs(secs: u64) -> Duration {
    Duration::from_secs(secs)
}

type Log = Rc<RefCell<Vec<u32>>>;

fn log() -> (Log, impl Fn(u32) + Clone + 'static) {
    let seen = Log::default();
    let into = Rc::clone(&seen);
    (seen, move |entry| into.borrow_mut().push(entry))
}

/// An answer that a test gives, and the waker of the future that waits.
#[derive(Clone, Default)]
struct Answer(Rc<RefCell<(Option<u32>, Option<Waker>)>>);

impl Answer {
    fn wait(&self) -> impl Future<Output = u32> + 'static {
        let answer = self.clone();
        poll_fn(move |cx| {
            let mut answer = answer.0.borrow_mut();
            answer.0.take().map_or_else(
                || {
                    answer.1 = Some(cx.waker().clone());
                    Poll::Pending
                },
                Poll::Ready,
            )
        })
    }

    fn waker(&self) -> Waker {
        self.0.borrow().1.clone().expect("the future was polled")
    }

    fn give(&self, value: u32) {
        self.0.borrow_mut().0 = Some(value);
        self.waker().wake();
    }
}

#[derive(Clone, Default)]
struct Manual {
    wakes: Rc<RefCell<Vec<Option<Duration>>>>,
    asks: Arc<AtomicUsize>,
}

impl Manual {
    fn asked(&self) -> usize {
        self.asks.load(Ordering::SeqCst)
    }
}

impl Host for Manual {
    fn now(&self) -> Duration {
        Duration::ZERO
    }

    fn wake_at(&self, due: Option<Duration>) {
        self.wakes.borrow_mut().push(due);
    }

    fn waker(&self) -> Arc<dyn Fn() + Send + Sync> {
        let asks = Arc::clone(&self.asks);
        Arc::new(move || {
            asks.fetch_add(1, Ordering::SeqCst);
        })
    }
}

fn current() -> Driver {
    Driver::current().expect("a clock is installed")
}

/// A future that writes its answer to `note`.
fn noting(answer: &Answer, note: impl Fn(u32) + 'static) -> impl Future<Output = ()> + 'static {
    let wait = answer.wait();
    async move { note(wait.await) }
}

/// A future that wakes itself each time, and counts.
fn spinning(count: &Rc<Cell<u32>>) -> impl Future<Output = ()> + 'static {
    let count = Rc::clone(count);
    poll_fn(move |cx| {
        count.set(count.get() + 1);
        cx.waker().wake_by_ref();
        Poll::Pending
    })
}

#[test]
fn a_future_is_polled_in_the_next_step_and_leaves_when_it_is_done() {
    let clock = TestClock::install();
    let (seen, note) = log();
    let answer = Answer::default();
    current().spawn(noting(&answer, note));
    assert!(answer.0.borrow().1.is_none(), "not polled by `spawn`");
    clock.run_due();
    assert!(kept() > 0);
    answer.give(7);
    assert!(seen.borrow().is_empty(), "not polled by the wake");
    clock.run_due();
    assert_eq!(*seen.borrow(), [7]);
    assert_eq!(kept(), 0);
    answer.waker().wake();
    clock.run_due();
}

#[test]
fn the_futures_that_are_ready_are_polled_before_each_timer() {
    let clock = TestClock::install();
    let (seen, note) = log();
    let answer = Answer::default();
    let (first, second, ready) = (note.clone(), note.clone(), note.clone());
    let give = answer.clone();
    timeout(secs(1), move |_| {
        first(1);
        give.give(2);
    });
    timeout(secs(1), move |_| second(3));
    current().spawn(noting(&answer, note));
    current().spawn(async move { ready(0) });
    clock.advance(secs(1));
    assert_eq!(*seen.borrow(), [0, 1, 2, 3]);
}

#[test]
fn a_cancel_drops_the_future_also_from_its_own_poll() {
    let clock = TestClock::install();
    let held = Rc::new(());
    let answer = Answer::default();
    let (kept_there, wait) = (Rc::clone(&held), answer.wait());
    let task = current().spawn(async move {
        wait.await;
        drop(kept_there);
    });
    clock.run_due();
    answer.waker().wake();
    current().cancel(task);
    assert_eq!(Rc::strong_count(&held), 1);
    current().cancel(task);
    clock.run_due();

    let own = Rc::new(Cell::new(0));
    let (id, inside, driver) = (Rc::clone(&own), Rc::clone(&held), current());
    own.set(current().spawn(poll_fn(move |_| {
        driver.cancel(id.get());
        assert_eq!(Rc::strong_count(&inside), 2, "it runs: not dropped yet");
        Poll::Pending
    })));
    clock.run_due();
    assert_eq!(Rc::strong_count(&held), 1);
    assert_eq!(kept(), 0);
}

#[test]
fn a_future_that_is_woken_twice_is_polled_once() {
    let clock = TestClock::install();
    let polls = Rc::new(Cell::new(0));
    let answer = Answer::default();
    let (count, store) = (Rc::clone(&polls), answer.clone());
    current().spawn(poll_fn(move |cx| {
        count.set(count.get() + 1);
        store.0.borrow_mut().1 = Some(cx.waker().clone());
        Poll::Pending
    }));
    clock.run_due();
    answer.waker().wake();
    answer.waker().wake();
    clock.run_due();
    assert_eq!(polls.get(), 2);
}

#[test]
fn a_future_that_always_wakes_itself_panics_with_a_message() {
    let clock = TestClock::install();
    let count = Rc::new(Cell::new(0));
    current().spawn(spinning(&count));
    let panic = catch_unwind(AssertUnwindSafe(|| clock.run_due())).unwrap_err();
    let message = panic.downcast_ref::<&str>().map(|text| (*text).to_owned());
    let message = message.or_else(|| panic.downcast_ref::<String>().cloned());
    assert!(message.unwrap().contains("100000 steps"));
    assert!(count.get() > 100_000);
}

#[test]
fn a_run_stops_a_future_that_wakes_itself_and_asks_by_the_time() {
    let host = Manual::default();
    let driver = Driver::new(host.clone());
    let count = Rc::new(Cell::new(0));
    driver.spawn(spinning(&count));
    assert_eq!(host.asked(), 1, "a future that is new asks for a run");
    driver.run();
    assert_eq!(count.get(), 1000);
    assert_eq!(host.asked(), 1, "a wake during a run does not ask");
    assert_eq!(host.wakes.borrow().last(), Some(&Some(Duration::ZERO)));
}

#[test]
fn a_wake_between_two_runs_asks_for_one_also_from_another_thread() {
    let host = Manual::default();
    let driver = Driver::new(host.clone());
    let answer = Answer::default();
    let (seen, note) = log();
    driver.spawn(noting(&answer, note));
    driver.run();
    assert_eq!(host.asked(), 1);
    let waker = answer.waker();
    std::thread::spawn(move || waker.wake()).join().unwrap();
    assert_eq!(host.asked(), 2);
    answer.0.borrow_mut().0 = Some(4);
    driver.run();
    assert_eq!(*seen.borrow(), [4]);
}

#[test]
fn after_a_panic_the_other_futures_that_were_ready_are_still_polled() {
    let clock = TestClock::install();
    let (seen, note) = log();
    current().spawn(async { panic!("simulated") });
    current().spawn(async move { note(1) });
    assert!(catch_unwind(AssertUnwindSafe(|| clock.run_due())).is_err());
    assert!(seen.borrow().is_empty());
    clock.run_due();
    assert_eq!(*seen.borrow(), [1]);
    assert_eq!(kept(), 0, "the future that panicked is gone");
}

#[test]
fn a_future_is_polled_in_a_batch_with_no_owner() {
    let clock = TestClock::install();
    let (seen, note) = log();
    let (ran, run) = log();
    let ((), owner) = scope(|| {
        let (first, set_first) = signal(0);
        let (second, set_second) = signal(0);
        effect(move || note(first.get() + second.get()));
        current().spawn(async move {
            set_first.set(1);
            set_second.set(2);
            timeout(secs(1), move |_| run(1));
        });
    });
    let ((), inner) = scope(|| clock.run_due());
    inner.dispose();
    assert_eq!(*seen.borrow(), [0, 3]);
    clock.advance(secs(1));
    assert_eq!(*ran.borrow(), [1], "no scope owns the timer");
    owner.dispose();
}

#[test]
fn a_clock_that_ends_drops_the_futures() {
    let held = Rc::new(());
    let (kept_here, answer) = (Rc::clone(&held), Answer::default());
    {
        let clock = TestClock::install();
        let wait = answer.wait();
        current().spawn(async move {
            wait.await;
            drop(kept_here);
        });
        clock.run_due();
    }
    assert_eq!(Rc::strong_count(&held), 1);
    answer.waker().wake();
}

#[test]
fn a_handle_can_be_cloned() {
    fn cloned<T: Clone>(value: &T) -> T {
        value.clone()
    }
    let handle = crate::handle::Handle::<u32>::new();
    assert!(cloned(&handle).get().is_none());
}

#[test]
fn a_timer_that_is_set_or_removed_keeps_the_request_for_a_ready_future() {
    let host = Manual::default();
    let driver = Driver::new(host.clone());
    let count = Rc::new(Cell::new(0));
    driver.spawn(spinning(&count));
    driver.run();
    let at_once = Some(Some(Duration::ZERO));
    assert_eq!(host.wakes.borrow().last().copied(), at_once);
    let timer = driver.enter(|| timeout(secs(5), |_| {}));
    assert_eq!(host.wakes.borrow().last().copied(), at_once);
    timer.cancel();
    assert_eq!(host.wakes.borrow().last().copied(), at_once);
}

#[test]
fn a_host_polls_the_futures_that_are_ready_before_each_timer_too() {
    let host = Manual::default();
    let driver = Driver::new(host);
    let (seen, note) = log();
    let answer = Answer::default();
    let (first, second, give) = (note.clone(), note.clone(), answer.clone());
    driver.enter(|| {
        timeout(secs(0), move |_| {
            first(1);
            give.give(2);
        });
        timeout(secs(0), move |_| second(3));
    });
    driver.spawn(noting(&answer, note));
    driver.run();
    assert_eq!(*seen.borrow(), [1, 2, 3]);
}

/// What a future holds, and drops when it is done with it. Its drop writes two
/// signals and sets a timer.
struct OnDrop(Option<Box<dyn FnOnce()>>);

impl Drop for OnDrop {
    fn drop(&mut self) {
        if let Some(run) = self.0.take() {
            run();
        }
    }
}

#[test]
fn a_future_that_goes_away_is_dropped_as_a_callback_runs() {
    for end in ["ready", "cancel", "panic"] {
        let clock = TestClock::install();
        let (seen, note) = log();
        let (ran, run) = log();
        let ((), owner) = scope(|| {
            let (first, set_first) = signal(0);
            let (second, set_second) = signal(0);
            effect(move || note(first.get() + second.get()));
            let guard = OnDrop(Some(Box::new(move || {
                set_first.set(1);
                set_second.set(2);
                timeout(secs(1), move |_| run(1));
            })));
            let own = Rc::new(Cell::new(0));
            let (id, driver) = (Rc::clone(&own), current());
            own.set(current().spawn(poll_fn(move |_| {
                let _held = &guard;
                match end {
                    "ready" => Poll::Ready(()),
                    "cancel" => {
                        driver.cancel(id.get());
                        Poll::Pending
                    }
                    _ => panic!("simulated"),
                }
            })));
        });
        let ((), inner) = scope(|| {
            let polled = catch_unwind(AssertUnwindSafe(|| clock.run_due()));
            assert_eq!(polled.is_err(), end == "panic");
        });
        inner.dispose();
        assert_eq!(*seen.borrow(), [0, 3], "batched: {end}");
        clock.advance(secs(1));
        assert_eq!(*ran.borrow(), [1], "no scope owns the timer: {end}");
        owner.dispose();
    }
}
