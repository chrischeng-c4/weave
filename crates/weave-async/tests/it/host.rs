//! A host with a time of its own, as the browser and the desktop have.

use std::cell::{Cell, RefCell};
use std::future::poll_fn;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use std::sync::Arc;
use std::task::{Poll, Waker};
use std::time::Duration;

use weave_async::testing::TestClock;
use weave_async::{Driver, Failure, Host, Timer, interval, load, timeout};
use weave_reactive::scope;

use crate::{log, millis, secs};

#[derive(Clone, Default)]
struct Manual {
    now: Rc<Cell<Duration>>,
    wakes: Rc<RefCell<Vec<Option<Duration>>>>,
}

impl Manual {
    fn last(&self) -> Option<Duration> {
        *self.wakes.borrow().last().expect("`wake_at` was called")
    }
}

impl Host for Manual {
    fn now(&self) -> Duration {
        self.now.get()
    }

    fn wake_at(&self, due: Option<Duration>) {
        self.wakes.borrow_mut().push(due);
    }

    fn waker(&self) -> Arc<dyn Fn() + Send + Sync> {
        Arc::new(|| {})
    }
}

fn manual() -> (Manual, Driver) {
    let host = Manual::default();
    (host.clone(), Driver::new(host))
}

#[test]
fn a_timer_is_made_with_the_driver_that_is_entered() {
    let (host, driver) = manual();
    let (seen, note) = log();
    let inside = note.clone();
    driver.enter(|| timeout(secs(1), move |_| inside(1)));
    timeout(secs(1), move |_| note(2));
    host.now.set(secs(1));
    driver.run();
    assert_eq!(*seen.borrow(), [1]);
}

#[test]
fn the_host_is_asked_for_the_next_due_time() {
    let (host, driver) = manual();
    let (first, second, third) = driver.enter(|| {
        let first = timeout(secs(5), |_| {});
        assert_eq!(host.last(), Some(secs(5)));
        let second = timeout(secs(9), |_| {});
        assert_eq!(
            host.wakes.borrow().len(),
            1,
            "the next due time is the same"
        );
        let third = timeout(secs(1), |_| {});
        (first, second, third)
    });
    assert_eq!(host.last(), Some(secs(1)));
    third.pause();
    assert_eq!(host.last(), Some(secs(5)));
    first.cancel();
    assert_eq!(host.last(), Some(secs(9)));
    second.cancel();
    assert_eq!(host.last(), None);
}

#[test]
fn a_run_that_is_early_asks_again() {
    let (host, driver) = manual();
    driver.enter(|| timeout(secs(5), |_| {}));
    host.now.set(secs(4));
    driver.run();
    assert_eq!(host.wakes.borrow().len(), 2);
    assert_eq!(host.last(), Some(secs(5)));
    host.now.set(secs(5));
    driver.run();
    assert_eq!(host.last(), None);
}

#[test]
fn a_run_reads_the_time_once() {
    let (host, driver) = manual();
    let (seen, note) = log();
    let time = Rc::clone(&host.now);
    driver.enter(|| {
        let (first, late, next) = (note.clone(), note.clone(), note);
        timeout(secs(1), move |_| {
            first(1);
            time.set(secs(100));
            let next = next.clone();
            timeout(secs(1), move |_| next(3));
        });
        timeout(secs(50), move |_| late(2));
    });
    host.now.set(secs(10));
    driver.run();
    assert_eq!(*seen.borrow(), [1]);
    assert_eq!(host.last(), Some(secs(11)), "from the time of the run");
    driver.run();
    assert_eq!(*seen.borrow(), [1, 3, 2]);
}

#[test]
fn a_run_stops_after_1000_steps_and_asks_for_another() {
    let (host, driver) = manual();
    let count = Rc::new(Cell::new(0));
    let ticks = Rc::clone(&count);
    driver.enter(|| {
        timeout(secs(0), move |timer: Timer| {
            ticks.set(ticks.get() + 1);
            timer.restart();
        })
    });
    let asked = host.wakes.borrow().len();
    driver.run();
    assert_eq!(count.get(), 1000);
    assert_eq!(host.wakes.borrow().len(), asked + 1);
    assert_eq!(host.last(), Some(secs(0)), "due at once");
    driver.run();
    assert_eq!(count.get(), 2000);
}

/// Timers that set timers, with a tie between two of them.
fn scenario(note: impl Fn(u32) + Clone + 'static) {
    let (a, b, c) = (note.clone(), note.clone(), note);
    timeout(secs(2), move |_| a(1));
    timeout(secs(1), move |_| {
        b(2);
        let (soon, tie) = (b.clone(), b.clone());
        timeout(secs(0), move |_| soon(3));
        timeout(secs(1), move |_| tie(4));
    });
    timeout(secs(2), move |_| c(5));
}

#[test]
fn the_order_is_that_of_the_test_clock() {
    let (from_clock, note) = log();
    {
        let clock = TestClock::install();
        scenario(note);
        clock.advance(secs(2));
    }
    let (from_host, note) = log();
    let (host, driver) = manual();
    driver.enter(|| scenario(note));
    for time in [secs(1), secs(2)] {
        host.now.set(time);
        driver.run();
    }
    assert_eq!(*from_clock.borrow(), [2, 3, 1, 5, 4]);
    assert_eq!(*from_host.borrow(), *from_clock.borrow());
}

#[test]
fn a_late_interval_runs_once_and_its_next_tick_is_on_the_old_grid() {
    let (host, driver) = manual();
    let (seen, note) = log();
    let ((), owner) = scope(|| {
        driver.enter(|| interval(secs(2), move |_| note(1)));
    });
    host.now.set(millis(11_500));
    driver.run();
    assert_eq!(seen.borrow().len(), 1, "five ticks are late");
    assert_eq!(host.last(), Some(secs(12)));
    host.now.set(secs(12));
    driver.run();
    assert_eq!(seen.borrow().len(), 2);
    assert_eq!(host.last(), Some(secs(14)), "a tick that is on time");
    owner.dispose();
    assert_eq!(host.last(), None);
}

#[test]
fn a_late_interval_that_restarts_itself_waits_a_whole_time() {
    let (host, driver) = manual();
    driver.enter(|| interval(secs(2), Timer::restart));
    host.now.set(secs(5));
    driver.run();
    assert_eq!(host.last(), Some(secs(7)));
}

#[test]
fn a_run_from_inside_a_callback_does_nothing() {
    let (host, driver) = manual();
    let (seen, note) = log();
    driver.enter(|| {
        let (again, first, second) = (driver.clone(), note.clone(), note);
        timeout(secs(1), move |_| {
            again.run();
            first(1);
        });
        timeout(secs(1), move |_| second(2));
    });
    host.now.set(secs(1));
    driver.run();
    assert_eq!(*seen.borrow(), [1, 2]);
}

#[test]
fn after_a_panic_the_host_is_asked_again() {
    let (host, driver) = manual();
    driver.enter(|| {
        timeout(secs(1), |_| panic!("simulated"));
        timeout(secs(3), |_| {});
    });
    host.now.set(secs(1));
    assert!(catch_unwind(AssertUnwindSafe(|| driver.run())).is_err());
    assert_eq!(host.last(), Some(secs(3)));
    host.now.set(secs(3));
    driver.run();
    assert_eq!(host.last(), None);
}

/// A future that wakes itself is always ready first, so the timer of a limit
/// never runs. The load gives it up, and the other timers go on.
#[test]
fn a_load_whose_future_wakes_itself_is_timed_out_at_its_limit() {
    let (host, driver) = manual();
    let (seen, note) = log();
    let polls = Rc::new(Cell::new(0));
    let count = Rc::clone(&polls);
    let tasks = driver.enter(|| {
        timeout(secs(3), move |_| note(1));
        load(
            || Some(()),
            move |(), _| {
                let count = Rc::clone(&count);
                poll_fn(move |cx| {
                    count.set(count.get() + 1);
                    cx.waker().wake_by_ref();
                    Poll::<Result<u32, ()>>::Pending
                })
            },
        )
        .time_limit(secs(5))
    });
    driver.run();
    host.now.set(millis(4999));
    driver.run();
    assert_eq!(tasks.error().get(), None, "not before its limit");
    assert!(seen.borrow().is_empty(), "held back by the future");
    let before = polls.get();
    host.now.set(secs(5));
    driver.run();
    assert_eq!(tasks.error().get(), Some(Failure::TimedOut));
    assert!(!tasks.running().get());
    assert_eq!(polls.get(), before + 1);
    assert_eq!(*seen.borrow(), [1]);
}

/// The order of the driver stays: a future that something else woke after its
/// limit still gets the answer of a timer that was due before the limit.
#[test]
fn a_late_run_still_gives_the_answer_of_an_earlier_timer_first() {
    let (host, driver) = manual();
    let answer = Rc::<Cell<Option<u32>>>::default();
    let waker = Rc::<RefCell<Option<Waker>>>::default();
    let (given, held) = (Rc::clone(&answer), Rc::clone(&waker));
    let tasks = driver.enter(|| {
        let waiting = Rc::clone(&waker);
        timeout(secs(5), move |_| {
            given.set(Some(7));
            waiting.borrow().as_ref().expect("polled").wake_by_ref();
        });
        load(
            || Some(()),
            move |(), _| {
                let (answer, held) = (Rc::clone(&answer), Rc::clone(&held));
                poll_fn(move |cx| {
                    *held.borrow_mut() = Some(cx.waker().clone());
                    answer
                        .get()
                        .map_or(Poll::Pending, |value| Poll::Ready(Ok::<_, ()>(value)))
                })
            },
        )
        .time_limit(secs(10))
    });
    driver.run();
    host.now.set(secs(12));
    waker.borrow().as_ref().expect("polled").wake_by_ref();
    driver.run();
    assert_eq!(tasks.value().get(), Some(7));
}
