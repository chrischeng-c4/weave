//! Integration tests of the signal runtime.

mod borrow;
mod detached;
mod lifecycle;
mod scope_slot;

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

use weave_reactive::{
    batch, effect, memo, on_cleanup, reset_shared_signals, scope, shared_signal, signal, untrack,
    with_shared_scope,
};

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

#[test]
fn batch_defers_and_deduplicates_effects() {
    let (runs, seen) = counter();
    let ((), owner) = scope(|| {
        let (first, set_first) = signal(0);
        let (second, set_second) = signal(0);
        effect(move || {
            let _ = first.get() + second.get();
            seen.set(seen.get() + 1);
        });
        assert_eq!(runs.get(), 1);

        let result = batch(|| {
            set_first.set(1);
            set_first.set(2);
            set_second.set(3);
            assert_eq!(runs.get(), 1, "effects must not run before batch exits");
            42
        });

        assert_eq!(result, 42);
        assert_eq!(runs.get(), 2, "effect runs once for all batched writes");
    });
    owner.dispose();
}

#[test]
fn nested_batch_flushes_only_when_outermost_exits() {
    let (runs, seen) = counter();
    let ((), owner) = scope(|| {
        let (a, set_a) = signal(0);
        let (b, set_b) = signal(0);
        effect(move || {
            let _ = a.get() + b.get();
            seen.set(seen.get() + 1);
        });
        assert_eq!(runs.get(), 1);

        batch(|| {
            set_a.set(1);
            let inner = batch(|| {
                set_b.set(2);
                set_a.set(3);
                "inner"
            });
            assert_eq!(inner, "inner");
            assert_eq!(runs.get(), 1, "inner batch exit must not flush");
            set_b.set(4);
        });

        assert_eq!(runs.get(), 2);
        assert_eq!((a.get(), b.get()), (3, 4));
    });
    owner.dispose();
}

#[test]
fn batch_recovers_depth_on_panic() {
    let (runs, seen) = counter();
    let ((), owner) = scope(|| {
        let (value, set_value) = signal(0);
        effect(move || {
            value.get();
            seen.set(seen.get() + 1);
        });
        assert_eq!(runs.get(), 1);

        let panicked = catch_unwind(AssertUnwindSafe(|| {
            batch(|| {
                set_value.set(1);
                panic!("boom inside batch");
            });
        }));
        assert!(panicked.is_err());
        assert_eq!(runs.get(), 1, "unwinding batch does not run effects");

        // Batch depth must be back to 0 so subsequent writes fire immediately.
        set_value.set(2);
        assert_eq!(runs.get(), 2);

        // Inner panic caught by outer batch still allows outer batch to flush.
        batch(|| {
            set_value.set(3);
            let inner = catch_unwind(AssertUnwindSafe(|| {
                batch(|| {
                    set_value.set(4);
                    panic!("inner boom");
                });
            }));
            assert!(inner.is_err());
            assert_eq!(runs.get(), 2, "outer batch is still active");
        });
        assert_eq!(runs.get(), 3);
        assert_eq!(value.get(), 4);
    });
    owner.dispose();
}

#[test]
fn batch_and_memo_prevent_diamond_glitches() {
    let seen = log();
    let ((), owner) = scope(|| {
        let (base, set_base) = signal(1);
        let (extra, set_extra) = signal(0);
        let doubled = memo(move || base.get() * 2);
        let combined = memo(move || doubled.get() + extra.get());
        let observed = Rc::clone(&seen);
        effect(move || {
            observed.borrow_mut().push(format!(
                "{}/{}/{}",
                base.get(),
                doubled.get(),
                combined.get()
            ));
        });
        assert_eq!(*seen.borrow(), ["1/2/2"]);

        // Single-source diamond without explicit batch.
        set_base.set(2);
        assert_eq!(*seen.borrow(), ["1/2/2", "2/4/4"]);

        // Multi-source diamond inside batch.
        batch(|| {
            set_base.set(10);
            set_extra.set(5);
        });
        assert_eq!(*seen.borrow(), ["1/2/2", "2/4/4", "10/20/25"]);
    });
    owner.dispose();
}

#[test]
fn memo_deduplicates_unchanged_values() {
    let (memo_runs, memo_seen) = counter();
    let (effect_runs, effect_seen) = counter();
    let ((), owner) = scope(|| {
        let (number, set_number) = signal(2);
        let is_even = memo(move || {
            memo_seen.set(memo_seen.get() + 1);
            number.get() % 2 == 0
        });
        let label = memo(move || if is_even.get() { "even" } else { "odd" });
        effect(move || {
            label.get();
            effect_seen.set(effect_seen.get() + 1);
        });
        assert!(is_even.get());
        assert_eq!(label.get(), "even");
        assert_eq!((memo_runs.get(), effect_runs.get()), (1, 1));

        // Same parity: `is_even` recomputes, value unchanged -> downstream skipped.
        set_number.set(4);
        assert!(is_even.get());
        assert_eq!((memo_runs.get(), effect_runs.get()), (2, 1));

        // Different parity: `is_even` changes -> `label` and `effect` update once.
        set_number.set(5);
        assert!(!is_even.get());
        assert_eq!(label.get(), "odd");
        assert_eq!((memo_runs.get(), effect_runs.get()), (3, 2));
    });
    owner.dispose();
}

#[test]
fn memo_tracks_dynamic_dependencies_and_disposes_with_scope() {
    let (computes, compute_seen) = counter();
    let (outer_a, set_a) = signal(1);
    let (outer_b, set_b) = signal(10);
    let (use_a, set_use_a) = signal(true);
    let (derived, inner) = scope(|| {
        memo(move || {
            compute_seen.set(compute_seen.get() + 1);
            if use_a.get() {
                outer_a.get()
            } else {
                outer_b.get()
            }
        })
    });
    assert_eq!(derived.get(), 1);
    assert_eq!(computes.get(), 1);

    set_b.set(20);
    assert_eq!(computes.get(), 1, "unused branch is not tracked");

    set_use_a.set(false);
    assert_eq!(derived.get(), 20);
    assert_eq!(computes.get(), 2);

    set_a.set(2);
    assert_eq!(computes.get(), 2, "old branch was unsubscribed");

    inner.dispose();
    set_b.set(30);
    assert_eq!(computes.get(), 2, "disposed scope stopped the memo");
}
#[test]
fn shared_signal_returns_same_signal_for_same_key_and_type() {
    with_shared_scope(|| {
        let (inits, init_seen) = counter();
        let (a_read, a_write) = shared_signal("shared-counter", || {
            init_seen.set(init_seen.get() + 1);
            10_i32
        });
        let init_seen_2 = Rc::clone(&inits);
        let (b_read, b_write) = shared_signal("shared-counter", || {
            init_seen_2.set(init_seen_2.get() + 1);
            999_i32
        });
        assert_eq!(inits.get(), 1, "init runs only once per key+type");
        assert_eq!(a_read.get(), 10);
        assert_eq!(b_read.get(), 10);

        a_write.set(42);
        assert_eq!(b_read.get(), 42);
        b_write.update(|n| *n += 8);
        assert_eq!(a_read.get(), 50);
    });
}

#[test]
fn shared_signal_distinguishes_same_key_with_different_types() {
    with_shared_scope(|| {
        let (num, set_num) = shared_signal("same-key", || 7_i32);
        let (text, set_text) = shared_signal("same-key", || String::from("hello"));
        assert_eq!(num.get(), 7);
        assert_eq!(text.get(), "hello");

        set_num.set(11);
        set_text.set(String::from("world"));
        assert_eq!(num.get(), 11);
        assert_eq!(text.get(), "world");
    });
}

#[test]
fn shared_signal_survives_individual_scope_disposal_and_notifies_other_scopes() {
    with_shared_scope(|| {
        let (runs, seen) = counter();
        let ((), island_a) = scope(|| {
            let (cart, set_cart) = shared_signal("cart-count", || 1_u32);
            set_cart.set(2);
            assert_eq!(cart.get(), 2);
        });
        // Disposing island A must not invalidate the shared signal for island B.
        island_a.dispose();

        let (writer, island_b) = scope(|| {
            let (cart, set_cart) = shared_signal("cart-count", || 0_u32);
            assert_eq!(cart.get(), 2);
            effect(move || {
                let _ = cart.get();
                seen.set(seen.get() + 1);
            });
            set_cart
        });
        assert_eq!(runs.get(), 1);

        let ((), island_c) = scope(|| {
            let (_, set_cart) = shared_signal("cart-count", || 0_u32);
            set_cart.set(5);
        });
        assert_eq!(runs.get(), 2, "island B reacted to island C's write");

        island_b.dispose();
        writer.set(6);
        assert_eq!(runs.get(), 2, "disposed island B no longer reacts");
        island_c.dispose();
    });
}

#[test]
fn with_shared_scope_isolates_nested_scopes_and_recovers_on_panic() {
    with_shared_scope(|| {
        let (outer, set_outer) = shared_signal("theme", || String::from("dark"));
        assert_eq!(outer.get(), "dark");

        with_shared_scope(|| {
            let (inner, set_inner) = shared_signal("theme", || String::from("light"));
            assert_eq!(inner.get(), "light");
            set_inner.set(String::from("high-contrast"));
            assert_eq!(inner.get(), "high-contrast");
        });

        assert_eq!(outer.get(), "dark", "outer shared signal was restored");
        set_outer.set(String::from("midnight"));

        let panicked = catch_unwind(AssertUnwindSafe(|| {
            with_shared_scope(|| {
                let (_, set_inner) = shared_signal("theme", || String::from("panic-theme"));
                set_inner.set(String::from("mutated"));
                panic!("boom");
            });
        }));
        assert!(panicked.is_err());

        assert_eq!(
            outer.get(),
            "midnight",
            "outer shared signal survives inner panic"
        );
        with_shared_scope(|| {
            let (fresh, _) = shared_signal("theme", || String::from("fresh"));
            assert_eq!(fresh.get(), "fresh");
        });
    });
}

#[test]
fn reset_shared_signals_clears_current_registry() {
    with_shared_scope(|| {
        let (read, write) = shared_signal("reset-key", || 1_i32);
        write.set(99);
        assert_eq!(read.get(), 99);

        reset_shared_signals();

        let (fresh, _) = shared_signal("reset-key", || 2_i32);
        assert_eq!(fresh.get(), 2);
    });
}

#[test]
fn shared_signal_init_is_untracked() {
    with_shared_scope(|| {
        let (runs, seen) = counter();
        let ((), owner) = scope(|| {
            let (dep, set_dep) = signal(10_i32);
            effect(move || {
                let (shared, _) = shared_signal("untracked-init", || dep.get());
                let _ = shared.get();
                seen.set(seen.get() + 1);
            });
            assert_eq!(runs.get(), 1);
            set_dep.set(20);
            assert_eq!(runs.get(), 1, "init did not subscribe enclosing effect");
        });
        owner.dispose();
    });
}

#[test]
fn scope_with_attaches_effects_and_cleanups_to_that_scope() {
    let (runs, seen) = counter();
    let (cleaned, cleaned_seen) = counter();
    let ((read, write), outer) = scope(|| signal(0_i32));
    let ((), owner) = scope(|| {});

    owner.with(|| {
        effect(move || {
            let _ = read.get();
            seen.set(seen.get() + 1);
        });
        on_cleanup(move || {
            cleaned_seen.set(cleaned_seen.get() + 1);
        });
    });

    assert_eq!(runs.get(), 1);
    write.set(1);
    assert_eq!(runs.get(), 2);
    assert_eq!(cleaned.get(), 0);

    owner.dispose();
    assert_eq!(cleaned.get(), 1);
    write.set(2);
    assert_eq!(runs.get(), 2, "effect stopped when scope was disposed");
    outer.dispose();
}
