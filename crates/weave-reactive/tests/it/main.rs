//! Integration tests of the signal runtime.

use std::cell::Cell;
use std::rc::Rc;

use weave_reactive::{effect, scope, signal, untrack};

fn counter() -> (Rc<Cell<u32>>, Rc<Cell<u32>>) {
    let count = Rc::new(Cell::new(0));
    (Rc::clone(&count), count)
}

#[test]
fn signal_returns_the_last_value() {
    let ((), owner) = scope(|| {
        let (value, set_value) = signal(1);
        assert_eq!(value.get(), 1);
        set_value.set(2);
        assert_eq!(value.get(), 2);
        set_value.update(|current| *current += 5);
        assert_eq!(value.get(), 7);
    });
    owner.dispose();
}

#[test]
fn effect_runs_once_at_creation_and_once_for_each_write() {
    let (runs, seen) = counter();
    let ((), owner) = scope(|| {
        let (value, set_value) = signal(0);
        effect(move || {
            value.get();
            seen.set(seen.get() + 1);
        });
        assert_eq!(runs.get(), 1);
        set_value.set(1);
        set_value.set(2);
        assert_eq!(runs.get(), 3);
    });
    owner.dispose();
}

#[test]
fn effect_does_not_run_for_a_signal_it_did_not_read() {
    let (runs, seen) = counter();
    let ((), owner) = scope(|| {
        let (read, _) = signal(0);
        let (_, set_other) = signal(0);
        effect(move || {
            read.get();
            seen.set(seen.get() + 1);
        });
        set_other.set(1);
        assert_eq!(runs.get(), 1);
    });
    owner.dispose();
}

#[test]
fn effect_follows_the_signals_of_its_last_run() {
    let (runs, seen) = counter();
    let ((), owner) = scope(|| {
        let (use_first, set_use_first) = signal(true);
        let (first, set_first) = signal(1);
        let (second, set_second) = signal(2);
        effect(move || {
            if use_first.get() {
                first.get();
            } else {
                second.get();
            }
            seen.set(seen.get() + 1);
        });
        set_second.set(20);
        assert_eq!(runs.get(), 1, "the first run did not read `second`");
        set_use_first.set(false);
        assert_eq!(runs.get(), 2);
        set_first.set(10);
        assert_eq!(runs.get(), 2, "the last run did not read `first`");
        set_second.set(30);
        assert_eq!(runs.get(), 3);
    });
    owner.dispose();
}

#[test]
fn untracked_read_does_not_subscribe() {
    let (runs, seen) = counter();
    let ((), owner) = scope(|| {
        let (value, set_value) = signal(0);
        effect(move || {
            untrack(|| value.get());
            value.get_untracked();
            seen.set(seen.get() + 1);
        });
        set_value.set(1);
        assert_eq!(runs.get(), 1);
    });
    owner.dispose();
}

#[test]
fn nested_effect_is_replaced_when_the_outer_effect_runs_again() {
    let (inner_runs, inner_seen) = counter();
    let ((), owner) = scope(|| {
        let (outer, set_outer) = signal(0);
        let (inner, set_inner) = signal(0);
        effect(move || {
            outer.get();
            let inner_seen = Rc::clone(&inner_seen);
            effect(move || {
                inner.get();
                inner_seen.set(inner_seen.get() + 1);
            });
        });
        assert_eq!(inner_runs.get(), 1);
        set_outer.set(1);
        assert_eq!(inner_runs.get(), 2, "the outer run made a new inner effect");
        set_inner.set(1);
        assert_eq!(
            inner_runs.get(),
            3,
            "only the newest inner effect runs; the old one was removed"
        );
    });
    owner.dispose();
}

#[test]
fn effect_that_writes_its_own_signal_does_not_loop() {
    let (runs, seen) = counter();
    let ((), owner) = scope(|| {
        let (value, set_value) = signal(0);
        effect(move || {
            let current = value.get();
            seen.set(seen.get() + 1);
            if current < 3 {
                set_value.set(current + 1);
            }
        });
        assert_eq!(runs.get(), 1);
        assert_eq!(value.get(), 1);
    });
    owner.dispose();
}

#[test]
fn disposed_scope_stops_its_effects() {
    let (runs, seen) = counter();
    let (outer_value, set_outer_value) = signal(0);
    let ((), owner) = scope(|| {
        effect(move || {
            outer_value.get();
            seen.set(seen.get() + 1);
        });
    });
    set_outer_value.set(1);
    assert_eq!(runs.get(), 2);
    owner.dispose();
    set_outer_value.set(2);
    assert_eq!(runs.get(), 2, "the effect was removed with its scope");
}

#[test]
#[should_panic(expected = "after its scope was disposed")]
fn read_after_dispose_panics() {
    let (value, owner) = scope(|| signal(1).0);
    owner.dispose();
    value.get();
}
