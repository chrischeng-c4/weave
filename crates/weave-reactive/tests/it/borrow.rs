//! Writes while a signal is borrowed by `with`, `with_untracked` or `update`
//! (ADR 0024). The effects wait until the borrow ends.

use std::cell::{Cell, RefCell};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

use weave_reactive::{ReadSignal, batch, effect, memo, scope, signal};

/// An effect that does what a list does: it reads `source` and writes what it
/// reads to `copy`.
fn mirror(source: ReadSignal<u32>, copy: weave_reactive::WriteSignal<u32>) -> Rc<Cell<u32>> {
    let runs = Rc::new(Cell::new(0));
    let count = Rc::clone(&runs);
    effect(move || {
        count.set(count.get() + 1);
        copy.set(source.get());
    });
    runs
}

#[test]
fn a_write_inside_with_reaches_the_borrowed_signal_after_it() {
    let ((), owner) = scope(|| {
        let (source, set_source) = signal(1);
        let (copy, set_copy) = signal(0);
        let runs = mirror(source, set_copy);
        copy.with(|held| {
            set_source.set(2);
            assert_eq!((*held, runs.get()), (1, 1), "the effect did not wait");
        });
        assert_eq!((copy.get(), runs.get()), (2, 2));
        copy.with_untracked(|_| set_source.set(3));
        assert_eq!((copy.get(), runs.get()), (3, 3));
    });
    owner.dispose();
}

#[test]
fn effects_wait_for_the_outermost_with_and_for_a_batch() {
    let ((), owner) = scope(|| {
        let (source, set_source) = signal(1);
        let (copy, set_copy) = signal(0);
        let (other, _) = signal(());
        let runs = mirror(source, set_copy);
        copy.with(|_| {
            other.with(|()| set_source.set(2));
            assert_eq!(runs.get(), 1, "the inner with ran the effects");
            batch(|| set_source.set(3));
            assert_eq!(runs.get(), 1, "a batch in a with ran the effects");
        });
        assert_eq!((copy.get(), runs.get()), (3, 2));
        batch(|| {
            copy.with(|_| set_source.set(4));
            assert_eq!(runs.get(), 2, "a with in a batch ran the effects");
        });
        assert_eq!((copy.get(), runs.get()), (4, 3));
    });
    owner.dispose();
}

#[test]
fn a_memo_is_new_inside_with_while_the_effects_wait() {
    let ((), owner) = scope(|| {
        let (source, set_source) = signal(1);
        let (other, _) = signal(());
        let double = memo(move || source.get() * 2);
        let seen = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&seen);
        effect(move || log.borrow_mut().push(double.get()));
        other.with(|()| {
            set_source.set(5);
            assert_eq!(double.get(), 10);
            assert_eq!(*seen.borrow(), [2]);
        });
        assert_eq!(*seen.borrow(), [2, 10]);
    });
    owner.dispose();
}

#[test]
fn a_memo_that_is_borrowed_waits_for_the_end_of_the_with() {
    let ((), owner) = scope(|| {
        let (source, set_source) = signal(1);
        let double = memo(move || source.get() * 2);
        let quadruple = memo(move || double.get() * 2);
        double.with(|held| {
            set_source.set(5);
            assert_eq!((*held, quadruple.get()), (2, 4));
        });
        assert_eq!((double.get(), quadruple.get()), (10, 20));
    });
    owner.dispose();
}

#[test]
fn effects_and_memos_wait_for_the_end_of_an_update() {
    let ((), owner) = scope(|| {
        let (total, set_total) = signal(0);
        let (source, set_source) = signal(1);
        let sum = memo(move || source.get() + total.get());
        let seen = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&seen);
        effect(move || log.borrow_mut().push((source.get(), total.get())));
        set_total.update(|total| {
            set_source.set(2);
            *total = 10;
        });
        assert_eq!(sum.get(), 12);
        assert_eq!(seen.borrow().last(), Some(&(2, 10)));
    });
    owner.dispose();
}

#[test]
fn a_with_inside_an_effect_leaves_the_order_of_effects_as_it_is() {
    let ((), owner) = scope(|| {
        let (start, set_start) = signal(0);
        let (source, set_source) = signal(0);
        let (copy, set_copy) = signal(0);
        mirror(source, set_copy);
        // The first run is outside of a flush, the next one is inside.
        effect(move || {
            let next = start.get() + 1;
            // Untracked: the mirror writes `copy` again each time.
            copy.with_untracked(|_| set_source.set(next));
        });
        assert_eq!(copy.get(), 1);
        set_start.set(4);
        assert_eq!(copy.get(), 5);
    });
    owner.dispose();
}

#[test]
fn a_panic_inside_with_drops_the_effects_that_wait() {
    let ((), owner) = scope(|| {
        let (source, set_source) = signal(1);
        let (copy, set_copy) = signal(0);
        let (other, _) = signal(());
        let runs = mirror(source, set_copy);
        let failed = catch_unwind(AssertUnwindSafe(|| {
            other.with(|()| {
                set_source.set(2);
                panic!("in a with");
            });
        }));
        assert!(failed.is_err());
        // A later borrow ends without the effects of the one that panicked.
        other.with(|()| ());
        assert_eq!(runs.get(), 1, "the effect that waited was not dropped");
        set_source.set(3);
        assert_eq!((copy.get(), runs.get()), (3, 2), "the runtime is stuck");

        // A panic that an outer `with` catches does not drop anything.
        other.with(|()| {
            set_source.set(4);
            let caught = catch_unwind(AssertUnwindSafe(|| other.with(|()| panic!("inner"))));
            assert!(caught.is_err());
        });
        assert_eq!((copy.get(), runs.get()), (4, 3));
    });
    owner.dispose();
}
