//! `debounce`.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use weave_async::testing::{TestClock, kept};
use weave_async::{Debounce, debounce, timeout};
use weave_reactive::{ScopeSlot, effect, scope, scope_slot, signal};

use crate::{log, millis, secs};

#[test]
fn it_runs_with_the_last_value_when_the_calls_stop() {
    let clock = TestClock::install();
    let (seen, note) = log();
    let ((), owner) = scope(|| {
        let save = debounce(secs(2), note);
        save.call(1);
        clock.advance(secs(1));
        save.call(2);
        clock.advance(millis(1999));
        assert!(seen.borrow().is_empty());
        clock.advance(millis(1));
        assert_eq!(*seen.borrow(), [2]);
        clock.advance(secs(60));
        assert_eq!(seen.borrow().len(), 1);
    });
    owner.dispose();
}

#[test]
fn flush_runs_a_value_that_waits_and_cancel_drops_it() {
    let clock = TestClock::install();
    let (seen, note) = log();
    let ((), owner) = scope(|| {
        let save = debounce(secs(2), note);
        save.flush();
        save.call(1);
        save.flush();
        assert_eq!(*seen.borrow(), [1]);
        save.flush();
        clock.advance(secs(5));
        save.call(2);
        save.cancel();
        save.cancel();
        save.flush();
        clock.advance(secs(5));
        assert_eq!(*seen.borrow(), [1]);
        save.call(3);
        clock.advance(secs(2));
        assert_eq!(*seen.borrow(), [1, 3]);
    });
    owner.dispose();
}

#[test]
fn a_value_that_is_replaced_cancelled_or_left_by_its_scope_is_dropped() {
    let clock = TestClock::install();
    let held = Rc::new(());
    let (save, owner) =
        scope(|| debounce(secs(1), |_: Rc<()>| panic!("no value gets to the function")));
    save.call(Rc::clone(&held));
    save.call(Rc::clone(&held));
    assert_eq!(Rc::strong_count(&held), 2);
    save.cancel();
    assert_eq!(Rc::strong_count(&held), 1);
    save.call(Rc::clone(&held));
    owner.dispose();
    assert_eq!(Rc::strong_count(&held), 1);
    assert_eq!(kept(), 0);
    save.call(Rc::clone(&held));
    assert_eq!(Rc::strong_count(&held), 1);
    save.flush();
    save.cancel();
    clock.advance(secs(5));
}

#[test]
fn its_function_can_call_again_and_a_flush_from_inside_does_nothing() {
    let clock = TestClock::install();
    let (seen, note) = log();
    let own = Rc::new(Cell::new(None::<Debounce<u32>>));
    let inner = Rc::clone(&own);
    let ((), owner) = scope(|| {
        own.set(Some(debounce(secs(1), move |value| {
            note(value);
            if value < 3 {
                let save = inner.get().unwrap();
                save.call(value + 1);
                save.flush();
            }
        })));
    });
    own.get().unwrap().call(1);
    clock.advance(secs(1));
    assert_eq!(*seen.borrow(), [1]);
    own.get().unwrap().flush();
    assert_eq!(*seen.borrow(), [1, 2]);
    clock.advance(secs(1));
    assert_eq!(*seen.borrow(), [1, 2, 3]);
    owner.dispose();
}

#[test]
fn outside_a_scope_it_stays() {
    let clock = TestClock::install();
    let (seen, note) = log();
    let save = debounce(secs(1), note);
    save.call(1);
    clock.advance(secs(1));
    save.call(2);
    clock.advance(secs(1));
    assert_eq!(*seen.borrow(), [1, 2]);
}

#[test]
fn a_flush_is_batched_has_no_owner_and_no_reader() {
    let clock = TestClock::install();
    let (seen, note) = log();
    let (sums, sum) = log();
    let (runs, run) = log();
    let (read, set_read) = signal(0);
    let slot = Rc::new(RefCell::new(None));
    let store = Rc::clone(&slot);
    let ((), owner) = scope(|| {
        let (first, set_first) = signal(0);
        let (second, set_second) = signal(0);
        effect(move || sum(first.get() + second.get()));
        store.replace(Some(debounce(secs(1), move |()| {
            set_first.set(1);
            set_second.set(2);
            read.get();
            let note = note.clone();
            timeout(secs(1), move |_| note(9));
        })));
    });
    let save = slot.borrow().unwrap();
    let ((), outer) = scope(|| {
        effect(move || {
            run(1);
            save.call(());
            save.flush();
        });
    });
    assert_eq!(*sums.borrow(), [0, 3]);
    set_read.set(1);
    assert_eq!(*runs.borrow(), [1]);
    owner.dispose();
    outer.dispose();
    clock.advance(secs(1));
    assert_eq!(*seen.borrow(), [9]);
}

#[test]
fn a_debounce_can_be_cloned() {
    fn cloned<T: Clone>(value: &T) -> T {
        value.clone()
    }
    let clock = TestClock::install();
    let (seen, note) = log();
    cloned(&debounce(secs(1), note)).call(1);
    clock.advance(secs(1));
    assert_eq!(*seen.borrow(), [1]);
}

#[test]
fn the_drop_of_an_old_value_can_end_the_scope_and_leaves_no_timer() {
    struct Closes(ScopeSlot);
    impl Drop for Closes {
        fn drop(&mut self) {
            self.0.clear();
        }
    }
    let clock = TestClock::install();
    let ((), owner) = scope(|| {
        let (dialog, before) = (scope_slot(), kept());
        let save = dialog
            .enter(|| debounce(secs(2), |_: Closes| panic!("the scope is gone")))
            .unwrap();
        save.call(Closes(dialog));
        save.call(Closes(dialog));
        assert_eq!(kept(), before);
        clock.advance(secs(2));
    });
    owner.dispose();
}
