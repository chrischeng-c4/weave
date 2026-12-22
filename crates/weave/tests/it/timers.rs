//! `weave` re-exports `weave-async` (ADR 0028): an app needs no other crate
//! for its timers and their native tests.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use weave::testing::{Calls, TestClock, kept};
use weave::{
    Debounce, Driver, Host, Timer, Write, WriteEach, debounce, interval, scope, timeout, write,
    write_each,
};

#[test]
fn the_timers_of_weave_run_with_its_test_clock() {
    let clock = TestClock::install();
    let count = Rc::new(Cell::new(0));
    let (once, each, last) = (Rc::clone(&count), Rc::clone(&count), Rc::clone(&count));
    let ((), owner) = scope(|| {
        let timer: Timer = timeout(Duration::from_secs(1), move |_| once.set(once.get() + 1));
        interval(Duration::from_secs(1), move |_| each.set(each.get() + 10));
        let search: Debounce<u32> = debounce(Duration::from_secs(1), move |value| {
            last.set(last.get() + value);
        });
        search.call(100);
        timer.pause();
        timer.resume();
    });
    clock.advance(Duration::from_secs(1));
    assert_eq!(count.get(), 111);
    owner.dispose();
    assert_eq!(kept(), 0);
}

/// The types of a host are there too.
#[test]
fn an_app_can_name_the_driver_and_its_host() {
    fn takes<H: Host + 'static>(host: H) -> Driver {
        Driver::new(host)
    }
    let _ = takes::<Still>;
}

struct Still;

impl Host for Still {
    fn now(&self) -> Duration {
        Duration::ZERO
    }

    fn wake_at(&self, _: Option<Duration>) {}

    fn waker(&self) -> std::sync::Arc<dyn Fn() + Send + Sync> {
        std::sync::Arc::new(|| {})
    }
}

/// `write` and `write_each` are there too (ADR 0028, decisions 21 to 26).
#[test]
fn the_writes_of_weave_run_with_its_test_clock() {
    let clock = TestClock::install();
    let calls = Calls::<u32, Result<u32, ()>>::new();
    let ((), owner) = scope(|| {
        let save: Write<u32, u32, ()> = write(calls.function());
        let each: WriteEach<u32, u32, u32, ()> = write_each(|n: &u32| *n, calls.function());
        assert!(save.run(1));
        assert!(each.run(2));
        assert_eq!(each.running(&2), Some(2));
        calls.next().unwrap().answer(Ok(10));
        calls.next().unwrap().answer(Ok(20));
        clock.run_due();
        assert_eq!(save.value().get(), Some(10));
        assert_eq!(each.running(&2), None);
    });
    owner.dispose();
    assert_eq!(kept(), 0);
}
