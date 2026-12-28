use std::cell::{Cell, RefCell};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

use weave_reactive::{
    ReadSignal, Scope, WriteSignal, batch, effect, on_cleanup, scope, shared_signal, signal,
    with_shared_scope,
};

#[test]
fn shared_initialization_keeps_the_first_completed_value_and_its_subscriptions() {
    with_shared_scope(|| {
        let (read, write) = shared_signal("page", || {
            let (inner, set_inner) = shared_signal("page", || 1);
            set_inner.set(inner.get() + 1);
            99
        });
        let (other, set_other) = shared_signal("page", || 0);
        let seen = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&seen);
        let ((), owner) = scope(|| effect(move || log.borrow_mut().push(other.get())));
        assert_eq!((read.get(), other.get()), (2, 2));
        write.set(3);
        assert_eq!(other.get(), 3);
        set_other.set(4);
        assert_eq!(read.get(), 4);
        assert_eq!(*seen.borrow(), [2, 3, 4]);
        owner.dispose();
    });
}

#[test]
fn disposing_an_owner_from_its_cleanup_cancels_the_pending_rerun() {
    let owner = Rc::new(RefCell::new(None::<Scope>));
    let calls = Rc::new(Cell::new(0));
    let (write, handle) = scope(|| {
        let (read, write) = signal(0);
        let owner = Rc::clone(&owner);
        let calls = Rc::clone(&calls);
        effect(move || {
            let _ = read.get();
            calls.set(calls.get() + 1);
            let owner = Rc::clone(&owner);
            on_cleanup(move || owner.borrow_mut().take().unwrap().dispose());
        });
        write
    });
    *owner.borrow_mut() = Some(handle);
    write.set(1);
    assert!(owner.borrow().is_none());
    assert_eq!(calls.get(), 1);
    assert!(catch_unwind(AssertUnwindSafe(|| write.set(2))).is_err());
}

#[test]
fn a_panicking_effect_clears_queued_work_and_allows_the_next_flush() {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let ((), owner) = scope(|| {
        let (trigger, set_trigger) = signal(0);
        let (other, set_other) = signal(0);
        effect(move || assert_ne!(trigger.get(), 1, "simulated render failure"));
        let log = Rc::clone(&seen);
        effect(move || log.borrow_mut().push(other.get()));
        let result = catch_unwind(AssertUnwindSafe(|| {
            batch(|| {
                set_other.set(1);
                set_trigger.set(1);
            });
        }));
        assert!(result.is_err());
        set_trigger.set(2);
        assert_eq!(*seen.borrow(), [0]);
        set_other.set(2);
        assert_eq!(*seen.borrow(), [0, 2]);
    });
    owner.dispose();
}

#[test]
fn a_queued_effect_can_disappear_without_discarding_the_next_live_one() {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let ((), source) = scope(|| {
        let (read, write) = signal(0);
        let ((), first) = scope(|| {
            let log = Rc::clone(&seen);
            effect(move || log.borrow_mut().push(("first", read.get())));
        });
        let log = Rc::clone(&seen);
        effect(move || log.borrow_mut().push(("second", read.get() + read.get())));
        batch(|| {
            write.set(2);
            first.dispose();
            write.set(3);
        });
        assert_eq!(*seen.borrow(), [("first", 0), ("second", 0), ("second", 6)]);
    });
    source.dispose();
}

#[test]
fn updating_a_signal_can_dispose_its_scope_before_subscribers_are_notified() {
    let (write, owner) = scope(|| {
        let (value, write) = signal(1);
        effect(move || assert_eq!(value.get(), 1));
        write
    });
    write.update(|v| {
        *v = 2;
        owner.dispose();
    });
    assert!(catch_unwind(AssertUnwindSafe(|| write.set(3))).is_err());
}

#[test]
fn a_leaked_island_and_cloned_handles_live_until_the_thread_ends() {
    // Cloning the handles must not require Clone on the value itself.
    struct Counter(u32);
    #[derive(Clone)]
    struct Bindings {
        read: ReadSignal<Counter>,
        write: WriteSignal<Counter>,
    }

    std::thread::spawn(|| {
        let (bindings, owner) = scope(|| {
            let (read, write) = signal(Counter(0));
            Bindings { read, write }
        });
        owner.leak();
        let copy = bindings.clone();
        copy.write.update(|n| n.0 += 1);
        assert_eq!(bindings.read.with(|n| n.0), 1);
        bindings.write.set(Counter(2));
        assert_eq!(copy.read.with(|n| n.0), 2);
    })
    .join()
    .unwrap();
}

#[test]
fn nested_shared_initialization_does_not_carry_values_into_another_request() {
    for (nested, expected) in [(false, 10), (true, 20), (false, 10)] {
        with_shared_scope(|| {
            let (read, write) = shared_signal("request", || {
                if nested {
                    let (_, set) = shared_signal("request", || 0);
                    set.set(20);
                }
                10
            });
            assert_eq!(read.get(), expected);
            write.set(99);
            let (again, _) = shared_signal("request", || 0);
            assert_eq!(again.get(), 99);
        });
    }
}

#[test]
fn disposing_a_scope_removes_its_signals_when_a_cleanup_panics() {
    struct DropMark(Rc<Cell<bool>>);
    impl Drop for DropMark {
        fn drop(&mut self) {
            self.0.set(true);
        }
    }

    let dropped = Rc::new(Cell::new(false));
    let first_ran = Rc::new(Cell::new(false));
    let dropped_mark = Rc::clone(&dropped);
    let first_flag = Rc::clone(&first_ran);

    let (write, owner) = scope(|| {
        let (_, write) = signal(DropMark(dropped_mark));
        on_cleanup(move || first_flag.set(true));
        on_cleanup(|| panic!("cleanup boom"));
        write
    });

    let result = catch_unwind(AssertUnwindSafe(|| owner.dispose()));
    assert!(result.is_err());
    assert!(
        !first_ran.get(),
        "earlier cleanup should be dropped without running after a later cleanup panics"
    );
    assert!(
        dropped.get(),
        "scope signals must be removed even when a cleanup panics"
    );
    assert!(
        catch_unwind(AssertUnwindSafe(
            || write.set(DropMark(Rc::new(Cell::new(false))))
        ))
        .is_err()
    );
}
