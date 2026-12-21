//! `timeout`, `interval` and the test clock.

use std::cell::{Cell, RefCell};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

use weave_async::testing::{TestClock, kept};
use weave_async::{Timer, debounce, interval, timeout};
use weave_reactive::{Scope, effect, scope, scope_slot, signal};

use crate::{log, millis, secs};

/// Counts the owners of `held`: one more for each function that is kept.
fn holding(after: u64, held: &Rc<()>) -> Timer {
    let held = Rc::clone(held);
    timeout(secs(after), move |_| {
        let _ = &held;
    })
}

#[test]
fn timers_run_by_due_time_and_then_by_age() {
    let clock = TestClock::install();
    let (seen, note) = log();
    let ((), owner) = scope(|| {
        let (a, b, c) = (note.clone(), note.clone(), note.clone());
        timeout(secs(3), move |_| a(3));
        timeout(secs(1), move |_| b(1));
        timeout(secs(3), move |_| c(4));
        clock.advance(millis(999));
        assert!(seen.borrow().is_empty());
        clock.advance(secs(10));
        assert_eq!(*seen.borrow(), [1, 3, 4]);
    });
    owner.dispose();
}

#[test]
fn a_timer_that_a_timer_sets_runs_in_the_same_advance_when_it_is_due() {
    let clock = TestClock::install();
    let (seen, note) = log();
    let ((), owner) = scope(|| {
        let (a, b) = (note.clone(), note.clone());
        timeout(secs(3), move |_| a(3));
        timeout(secs(1), move |_| {
            b(1);
            let (next, late, now) = (b.clone(), b.clone(), b.clone());
            timeout(secs(1), move |_| next(2));
            timeout(secs(5), move |_| late(6));
            timeout(millis(0), move |_| now(0));
        });
        clock.advance(secs(4));
    });
    assert_eq!(*seen.borrow(), [1, 0, 2, 3]);
    owner.dispose();
}

#[test]
fn a_timer_of_zero_runs_at_run_due_and_not_before() {
    let clock = TestClock::install();
    let (seen, note) = log();
    let ((), owner) = scope(|| {
        timeout(secs(0), move |_| note(1));
    });
    assert!(seen.borrow().is_empty());
    clock.run_due();
    assert_eq!(*seen.borrow(), [1]);
    owner.dispose();
}

#[test]
fn a_paused_timeout_keeps_the_time_left_and_a_second_call_does_nothing() {
    let clock = TestClock::install();
    let (seen, note) = log();
    let ((), owner) = scope(|| {
        let notice = timeout(secs(6), move |_| note(1));
        clock.advance(secs(1));
        notice.resume();
        clock.advance(secs(4));
        notice.pause();
        clock.advance(secs(30));
        notice.pause();
        clock.advance(secs(30));
        notice.resume();
        notice.resume();
        clock.advance(millis(999));
        assert!(seen.borrow().is_empty());
        clock.advance(millis(1));
        assert_eq!(*seen.borrow(), [1]);
    });
    owner.dispose();
}

#[test]
fn after_a_timeout_ran_only_restart_does_something() {
    let clock = TestClock::install();
    let (seen, note) = log();
    let ((), owner) = scope(|| {
        let notice = timeout(secs(1), move |_| note(1));
        clock.advance(secs(1));
        notice.pause();
        notice.resume();
        clock.advance(secs(60));
        assert_eq!(seen.borrow().len(), 1);
        notice.restart();
        clock.advance(secs(1));
        assert_eq!(seen.borrow().len(), 2);
    });
    owner.dispose();
}

#[test]
fn a_restart_gives_the_whole_time_and_ends_a_pause() {
    let clock = TestClock::install();
    let (seen, note) = log();
    let ((), owner) = scope(|| {
        let notice = timeout(secs(6), move |_| note(1));
        clock.advance(secs(5));
        notice.restart();
        clock.advance(secs(5));
        assert!(seen.borrow().is_empty());
        notice.pause();
        clock.advance(secs(60));
        notice.restart();
        notice.resume();
        clock.advance(secs(5));
        assert!(seen.borrow().is_empty());
        clock.advance(secs(1));
        assert_eq!(*seen.borrow(), [1]);
    });
    owner.dispose();
}

#[test]
fn a_cancel_is_final_and_frees_the_function() {
    let clock = TestClock::install();
    let held = Rc::new(());
    let ((), owner) = scope(|| {
        for paused in [false, true] {
            let timer = holding(1, &held);
            if paused {
                timer.pause();
            }
            timer.cancel();
            assert_eq!(Rc::strong_count(&held), 1);
            timer.cancel();
            timer.resume();
            timer.restart();
            timer.pause();
            clock.advance(secs(5));
            assert_eq!(kept(), 0);
        }
        let ran = holding(1, &held);
        clock.advance(secs(1));
        ran.cancel();
        assert_eq!(Rc::strong_count(&held), 1);
    });
    owner.dispose();
}

#[test]
fn the_end_of_the_scope_stops_the_timers_and_frees_them() {
    let clock = TestClock::install();
    let held = Rc::new(());
    let (seen, note) = log();
    let (timers, owner) = scope(|| {
        let tick = note.clone();
        [
            holding(1, &held),
            timeout(secs(1), move |_| note(1)),
            interval(secs(1), move |_| tick(2)),
        ]
    });
    assert!(kept() > 0);
    owner.dispose();
    assert_eq!(kept(), 0);
    assert_eq!(Rc::strong_count(&held), 1);
    for timer in timers {
        timer.pause();
        timer.resume();
        timer.restart();
        timer.cancel();
    }
    clock.advance(secs(60));
    assert!(seen.borrow().is_empty());
}

#[test]
fn a_timer_of_an_effect_ends_when_the_effect_runs_again() {
    let clock = TestClock::install();
    let (seen, note) = log();
    let ((), owner) = scope(|| {
        let (value, set_value) = signal(1);
        effect(move || {
            let (value, note) = (value.get(), note.clone());
            timeout(secs(1), move |_| note(value));
        });
        set_value.set(2);
        clock.advance(secs(5));
    });
    assert_eq!(*seen.borrow(), [2]);
    owner.dispose();
}

#[test]
fn a_callback_can_end_its_own_scope() {
    let clock = TestClock::install();
    let (seen, note) = log();
    for repeats in [false, true] {
        let slot = Rc::new(RefCell::new(None::<Scope>));
        let (close, note) = (Rc::clone(&slot), note.clone());
        let run = move |_: Timer| {
            note(1);
            if let Some(scope) = close.borrow_mut().take() {
                scope.dispose();
            }
        };
        let ((), owner) = scope(|| {
            if repeats {
                interval(secs(1), run);
            } else {
                timeout(secs(1), run);
            }
        });
        slot.replace(Some(owner));
        clock.advance(secs(10));
        assert_eq!(kept(), 0);
    }
    assert_eq!(*seen.borrow(), [1, 1]);
}

/// A notice that appears below a pointer that does not move gets no
/// `pointerenter`. So its timer looks at the pointer when it is due.
#[test]
fn a_notice_stays_while_the_pointer_is_on_it_without_a_pointer_event() {
    let clock = TestClock::install();
    let hovered = Rc::new(Cell::new(true));
    let (seen, note) = log();
    let pointer = Rc::clone(&hovered);
    let ((), owner) = scope(|| {
        timeout(secs(6), move |timer| {
            if pointer.get() {
                timer.restart();
            } else {
                note(1);
            }
        });
    });
    clock.advance(secs(20));
    assert!(seen.borrow().is_empty(), "looked at 6, 12 and 18");
    hovered.set(false);
    clock.advance(secs(3));
    assert!(seen.borrow().is_empty());
    clock.advance(secs(1));
    assert_eq!(*seen.borrow(), [1]);
    clock.advance(secs(60));
    assert_eq!(seen.borrow().len(), 1);
    owner.dispose();
}

#[test]
fn an_interval_runs_each_time_until_it_is_cancelled() {
    let clock = TestClock::install();
    let (seen, note) = log();
    let ((), owner) = scope(|| {
        let ticks = interval(secs(2), move |_| note(1));
        clock.advance(secs(7));
        assert_eq!(seen.borrow().len(), 3);
        clock.advance(millis(500));
        ticks.pause();
        clock.advance(secs(60));
        ticks.resume();
        clock.advance(millis(499));
        assert_eq!(seen.borrow().len(), 3, "half a second was left");
        clock.advance(millis(1));
        assert_eq!(seen.borrow().len(), 4);
        clock.advance(secs(1));
        ticks.restart();
        clock.advance(millis(1999));
        assert_eq!(seen.borrow().len(), 4);
        clock.advance(millis(1));
        assert_eq!(seen.borrow().len(), 5);
        ticks.cancel();
        clock.advance(secs(60));
        assert_eq!(seen.borrow().len(), 5);
    });
    owner.dispose();
}

#[test]
fn an_interval_can_pause_restart_and_cancel_itself() {
    let clock = TestClock::install();
    let (seen, note) = log();
    let slot = Rc::new(Cell::new(None::<Timer>));
    let store = Rc::clone(&slot);
    let count = Cell::new(0);
    let ((), owner) = scope(|| {
        store.set(Some(interval(secs(2), move |timer| {
            count.set(count.get() + 1);
            note(count.get());
            match count.get() {
                1 => timer.restart(),
                2 => timer.pause(),
                _ => timer.cancel(),
            }
        })));
    });
    clock.advance(millis(3999));
    assert_eq!(*seen.borrow(), [1]);
    clock.advance(millis(1));
    assert_eq!(*seen.borrow(), [1, 2], "one whole time after the restart");
    clock.advance(secs(60));
    assert_eq!(seen.borrow().len(), 2);
    slot.get().unwrap().resume();
    clock.advance(secs(60));
    assert_eq!(*seen.borrow(), [1, 2, 3]);
    owner.dispose();
}

#[test]
fn an_interval_of_zero_is_one_millisecond() {
    let clock = TestClock::install();
    let (seen, note) = log();
    let ((), owner) = scope(|| {
        interval(secs(0), move |_| note(1));
    });
    clock.run_due();
    assert!(seen.borrow().is_empty());
    clock.advance(millis(5));
    assert_eq!(seen.borrow().len(), 5);
    owner.dispose();
}

#[test]
fn a_timeout_outside_a_scope_frees_its_function_after_it_ran() {
    let clock = TestClock::install();
    let held = Rc::new(());
    let timer = holding(1, &held);
    assert_eq!(Rc::strong_count(&held), 2);
    clock.advance(secs(1));
    assert_eq!(Rc::strong_count(&held), 1);
    assert_eq!(kept(), 0);
    timer.restart();
    assert_eq!(kept(), 0);
}

#[test]
fn a_timeout_outside_a_scope_stays_while_it_is_paused_or_starts_again() {
    let clock = TestClock::install();
    let paused = Rc::new(());
    let timer = holding(1, &paused);
    timer.pause();
    clock.advance(secs(60));
    assert_eq!(Rc::strong_count(&paused), 2);
    timer.resume();
    clock.advance(secs(1));
    assert_eq!(Rc::strong_count(&paused), 1);

    let (seen, note) = log();
    let again = Cell::new(true);
    timeout(secs(1), move |timer| {
        note(1);
        if again.replace(false) {
            timer.restart();
        }
    });
    clock.advance(secs(5));
    assert_eq!(seen.borrow().len(), 2);
    assert_eq!(kept(), 0);
}

#[test]
fn an_interval_outside_a_scope_runs_until_it_is_cancelled() {
    let clock = TestClock::install();
    let held = Rc::new(());
    let kept_here = Rc::clone(&held);
    let timer = interval(secs(1), move |_| {
        let _ = &kept_here;
    });
    clock.advance(secs(30));
    assert_eq!(Rc::strong_count(&held), 2);
    timer.cancel();
    assert_eq!(Rc::strong_count(&held), 1);
    assert_eq!(kept(), 0);
}

#[test]
fn a_callback_is_batched_has_no_owner_and_no_reader() {
    let clock = TestClock::install();
    let (seen, note) = log();
    let (runs, run) = log();
    let (read, set_read) = signal(0);
    let ((), owner) = scope(|| {
        let (first, set_first) = signal(0);
        let (second, set_second) = signal(0);
        effect(move || note(first.get() + second.get()));
        let inner = run.clone();
        timeout(secs(1), move |_| {
            set_first.set(1);
            set_second.set(2);
            read.get();
            let inner = inner.clone();
            timeout(secs(1), move |_| inner(9));
        });
    });
    let advance = Rc::new(clock);
    let clock = Rc::clone(&advance);
    let ((), outer) = scope(|| {
        effect(move || {
            run(1);
            clock.advance(secs(1));
        });
    });
    assert_eq!(*seen.borrow(), [0, 3], "one run for two writes");
    set_read.set(1);
    assert_eq!(*runs.borrow(), [1], "the effect did not subscribe");
    owner.dispose();
    outer.dispose();
    advance.advance(secs(1));
    assert_eq!(*runs.borrow(), [1, 9], "no scope owns the inner timer");
}

#[test]
fn a_timer_keeps_the_clock_that_it_was_made_with() {
    let first = TestClock::install();
    let (seen, note) = log();
    let timer = timeout(secs(1), move |_| note(1));
    {
        let second = TestClock::install();
        timer.pause();
        timer.resume();
        second.advance(secs(10));
        assert!(seen.borrow().is_empty());
    }
    first.advance(secs(1));
    assert_eq!(*seen.borrow(), [1]);
}

#[test]
fn a_clock_that_ends_drops_what_it_kept_and_gives_back_the_one_before() {
    let outer = TestClock::install();
    let held = Rc::new(());
    let (seen, note) = log();
    let timer = {
        let _inner = TestClock::install();
        let timer = holding(1, &held);
        timer.pause();
        holding(1, &held);
        timer
    };
    assert_eq!(Rc::strong_count(&held), 1);
    assert_eq!(kept(), 0);
    timer.resume();
    timeout(secs(1), move |_| note(1));
    outer.advance(secs(1));
    assert_eq!(*seen.borrow(), [1]);
}

#[test]
fn a_timer_of_zero_without_an_end_panics_with_a_message() {
    let clock = TestClock::install();
    let ((), owner) = scope(|| {
        timeout(secs(0), Timer::restart);
    });
    let panic = catch_unwind(AssertUnwindSafe(|| clock.run_due())).unwrap_err();
    let message = panic.downcast_ref::<&str>().map(|text| (*text).to_owned());
    let message = message.or_else(|| panic.downcast_ref::<String>().cloned());
    assert!(message.unwrap().contains("100000 steps"));
    owner.dispose();
}

#[test]
fn after_a_panic_in_a_callback_the_clock_works_and_an_interval_goes_on() {
    let clock = TestClock::install();
    let (seen, note) = log();
    let ((), owner) = scope(|| {
        let first = Cell::new(true);
        interval(secs(1), move |_| {
            assert!(!first.replace(false), "simulated");
            note(1);
        });
    });
    assert!(catch_unwind(AssertUnwindSafe(|| clock.advance(secs(1)))).is_err());
    clock.advance(secs(1));
    assert_eq!(*seen.borrow(), [1]);
    owner.dispose();
}

#[test]
fn the_clock_cannot_advance_from_inside_its_own_timer() {
    let clock = Rc::new(TestClock::install());
    let inner = Rc::clone(&clock);
    let (seen, note) = log();
    let ((), owner) = scope(|| {
        timeout(secs(1), move |_| {
            let nested = catch_unwind(AssertUnwindSafe(|| inner.advance(secs(1))));
            note(u32::from(nested.is_err()));
        });
    });
    clock.advance(secs(1));
    assert_eq!(*seen.borrow(), [1]);
    owner.dispose();
}

#[test]
fn a_timer_can_be_cloned() {
    fn cloned<T: Clone>(value: &T) -> T {
        value.clone()
    }
    let clock = TestClock::install();
    let (seen, note) = log();
    cloned(&timeout(secs(1), move |_| note(1))).cancel();
    clock.advance(secs(5));
    assert!(seen.borrow().is_empty());
}

#[test]
fn clocks_that_end_in_the_order_they_came_leave_no_driver_behind() {
    let first = TestClock::install();
    let second = TestClock::install();
    drop(first);
    let (seen, note) = log();
    timeout(secs(1), move |_| note(1));
    second.advance(secs(1));
    assert_eq!(*seen.borrow(), [1], "the newer clock is still the one");
    drop(second);
    timeout(secs(1), |_| {});
    assert_eq!(kept(), 0, "no driver is left");
}

#[test]
fn a_timer_that_is_set_while_the_clock_ends_is_not_kept() {
    struct SetsATimer(Rc<()>);
    impl Drop for SetsATimer {
        fn drop(&mut self) {
            let held = Rc::clone(&self.0);
            timeout(secs(1), move |_| drop(held.clone()));
        }
    }
    let held = Rc::new(());
    {
        let _clock = TestClock::install();
        let guard = SetsATimer(Rc::clone(&held));
        timeout(secs(1), move |_| {
            let _ = &guard;
        });
    }
    assert_eq!(Rc::strong_count(&held), 1);
    assert_eq!(kept(), 0);
}

#[test]
fn a_timeout_outside_a_scope_that_panics_is_freed_too() {
    let clock = TestClock::install();
    let held = Rc::new(());
    let inside = Rc::clone(&held);
    timeout(secs(1), move |_| {
        let _ = &inside;
        panic!("simulated");
    });
    assert!(catch_unwind(AssertUnwindSafe(|| clock.advance(secs(1)))).is_err());
    assert_eq!(Rc::strong_count(&held), 1);
    assert_eq!(kept(), 0);
}

#[test]
fn what_a_clock_drops_when_it_ends_has_no_owner_and_no_reader() {
    struct OnDrop(Box<dyn Fn()>);
    impl Drop for OnDrop {
        fn drop(&mut self) {
            (self.0)();
        }
    }
    let (seen, note) = log();
    let (runs, run) = log();
    let (read, set_read) = signal(0);
    let made = Rc::new(RefCell::new(Vec::new()));
    let ((), owner) = scope(|| {
        let (first, set_first) = signal(0);
        let (second, set_second) = signal(0);
        effect(move || note(first.get() + second.get()));
        let into = Rc::clone(&made);
        // A guard in a timer, and one in a debounce that has no timer.
        let guard = move || {
            let into = Rc::clone(&into);
            OnDrop(Box::new(move || {
                into.borrow_mut().push(signal(1).0);
                read.get();
                set_first.update(|value| *value += 1);
                set_second.update(|value| *value += 1);
            }))
        };
        let clock = TestClock::install();
        let (in_timer, in_debounce) = (guard(), guard());
        timeout(secs(1), move |_| {
            let _ = &in_timer;
        });
        debounce(secs(1), move |()| {
            let _ = &in_debounce;
        });
        let clock = Cell::new(Some(clock));
        effect(move || {
            run(1);
            drop(clock.take());
        });
    });
    assert_eq!(*seen.borrow(), [0, 4], "one batch");
    set_read.set(1);
    assert_eq!(*runs.borrow(), [1], "the effect did not subscribe");
    owner.dispose();
    assert_eq!(made.borrow().len(), 2);
    for value in made.borrow().iter() {
        assert_eq!(value.get(), 1, "no scope or effect owns the signal");
    }
}

#[test]
fn a_slot_ends_the_timers_that_were_made_in_it_also_from_an_event_handler() {
    let clock = TestClock::install();
    let (seen, note) = log();
    let (slot, owner) = scope(scope_slot);
    // From here on as in an event handler: no scope runs.
    let open = |mark: u32| {
        let (tick, save) = (note.clone(), note.clone());
        slot.enter(|| {
            timeout(secs(1), move |_| tick(mark));
            debounce(secs(1), save).call(mark + 10);
        })
    };
    open(1);
    open(2);
    clock.advance(secs(1));
    assert_eq!(*seen.borrow(), [2, 12], "the first ones are gone");
    open(3);
    slot.clear();
    clock.advance(secs(5));
    assert_eq!(seen.borrow().len(), 2);
    owner.dispose();
    assert_eq!(kept(), 0);
}
