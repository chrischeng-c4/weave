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

type Log = Rc<std::cell::RefCell<Vec<String>>>;

fn log() -> Log {
    Rc::default()
}

#[test]
fn cleanups_run_once_newest_first_when_the_scope_is_disposed() {
    let log = log();
    let ((), owner) = scope(|| {
        for name in ["a", "b", "c"] {
            let log = Rc::clone(&log);
            weave_reactive::on_cleanup(move || log.borrow_mut().push(name.to_owned()));
        }
    });
    assert!(log.borrow().is_empty());
    owner.dispose();
    assert_eq!(*log.borrow(), ["c", "b", "a"]);
}

#[test]
fn a_cleanup_can_still_read_the_signals_of_the_scope() {
    let log = log();
    let ((), owner) = scope(|| {
        let (value, _) = signal(7);
        let log = Rc::clone(&log);
        weave_reactive::on_cleanup(move || log.borrow_mut().push(value.get().to_string()));
    });
    owner.dispose();
    assert_eq!(*log.borrow(), ["7"]);
}

#[test]
fn cleanups_of_nested_effects_run_with_the_scope() {
    let log = log();
    let ((), owner) = scope(|| {
        let log = Rc::clone(&log);
        effect(move || {
            let log = Rc::clone(&log);
            weave_reactive::on_cleanup({
                let log = Rc::clone(&log);
                move || log.borrow_mut().push("outer".into())
            });
            effect(move || {
                let log = Rc::clone(&log);
                weave_reactive::on_cleanup(move || log.borrow_mut().push("inner".into()));
            });
        });
    });
    owner.dispose();
    assert_eq!(*log.borrow(), ["inner", "outer"]);
}

#[test]
fn an_effect_cleanup_runs_before_the_next_run() {
    let log = log();
    let ((), owner) = scope(|| {
        let (value, set_value) = signal(1);
        let log = Rc::clone(&log);
        effect(move || {
            let now = value.get();
            log.borrow_mut().push(format!("run {now}"));
            let log = Rc::clone(&log);
            weave_reactive::on_cleanup(move || log.borrow_mut().push(format!("clean {now}")));
        });
        set_value.set(2);
    });
    owner.dispose();
    assert_eq!(*log.borrow(), ["run 1", "clean 1", "run 2", "clean 2"]);
}

#[test]
fn a_cleanup_outside_a_scope_never_runs() {
    let (runs, seen) = counter();
    weave_reactive::on_cleanup(move || seen.set(1));
    assert_eq!(runs.get(), 0);
}

#[test]
fn effects_stop_after_dispose() {
    let (runs, seen) = counter();
    let (set_value, outer) = scope(|| {
        let (value, set_value) = signal(0);
        let ((), inner) = scope(|| {
            effect(move || {
                value.get();
                seen.set(seen.get() + 1);
            });
        });
        inner.dispose();
        set_value
    });
    set_value.set(1);
    assert_eq!(runs.get(), 1);
    outer.dispose();
}

#[test]
fn a_cleanup_that_writes_a_signal_does_not_run_the_effects_of_its_scope() {
    let log = log();
    let ((), owner) = scope(|| {
        let (value, set_value) = signal(1);
        let effect_log = Rc::clone(&log);
        effect(move || {
            let now = value.get();
            effect_log.borrow_mut().push(format!("open {now}"));
            let close_log = Rc::clone(&effect_log);
            weave_reactive::on_cleanup(move || close_log.borrow_mut().push(format!("close {now}")));
        });
        let scope_log = Rc::clone(&log);
        weave_reactive::on_cleanup(move || {
            scope_log
                .borrow_mut()
                .push("scope cleanup writes signal".into());
            set_value.set(2);
        });
    });
    owner.dispose();
    assert_eq!(
        *log.borrow(),
        ["open 1", "scope cleanup writes signal", "close 1"]
    );
}

#[test]
fn a_cleanup_that_writes_a_signal_does_not_run_nested_effects_of_an_effect() {
    let log = log();
    let ((), owner) = scope(|| {
        let (trigger, set_trigger) = signal(0);
        let (inner_value, set_inner) = signal(1);
        let outer_log = Rc::clone(&log);
        effect(move || {
            let round = trigger.get();
            let inner_log = Rc::clone(&outer_log);
            effect(move || {
                let now = inner_value.get();
                inner_log.borrow_mut().push(format!("open {round}/{now}"));
                let close_log = Rc::clone(&inner_log);
                weave_reactive::on_cleanup(move || {
                    close_log.borrow_mut().push(format!("close {round}/{now}"));
                });
            });
            // Runs before the next run of this effect, and writes a signal
            // that the nested effect read.
            weave_reactive::on_cleanup(move || set_inner.set(2));
        });
        set_trigger.set(1);
    });
    owner.dispose();
    assert_eq!(
        *log.borrow(),
        ["open 0/1", "close 0/1", "open 1/2", "close 1/2"]
    );
}

#[test]
fn a_cleanup_that_writes_an_outer_signal_runs_the_outer_effects() {
    let log = log();
    let ((value, set_value), outer) = scope(|| {
        let (value, set_value) = signal(0);
        let seen = Rc::clone(&log);
        effect(move || seen.borrow_mut().push(format!("outer {}", value.get())));
        (value, set_value)
    });
    let _ = value;
    let ((), inner) = scope(|| {
        weave_reactive::on_cleanup(move || set_value.set(5));
    });
    inner.dispose();
    assert_eq!(*log.borrow(), ["outer 0", "outer 5"]);
    outer.dispose();
}
