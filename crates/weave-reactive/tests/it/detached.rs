//! `detached`: no owner and no reader.

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

use weave_reactive::{detached, effect, on_cleanup, scope, signal};

#[test]
fn what_is_made_there_has_no_owner() {
    let cleaned = Rc::new(Cell::new(false));
    let seen = Rc::clone(&cleaned);
    let (value, owner) = scope(|| {
        detached(|| {
            on_cleanup(move || seen.set(true));
            signal(1).0
        })
    });
    owner.dispose();
    assert_eq!(value.get(), 1, "the scope did not own the signal");
    assert!(!cleaned.get());
}

#[test]
fn a_read_there_subscribes_nothing_and_the_context_comes_back() {
    let runs = Rc::new(Cell::new(0));
    let count = Rc::clone(&runs);
    let cleaned = Rc::new(Cell::new(false));
    let ended = Rc::clone(&cleaned);
    let ((), owner) = scope(|| {
        let (value, set_value) = signal(0);
        let (other, set_other) = signal(0);
        effect(move || {
            count.set(count.get() + 1);
            assert_eq!(detached(|| value.get_untracked() + value.get()), 0);
            other.get();
        });
        set_value.set(1);
        assert_eq!(runs.get(), 1);
        set_value.set(0);
        set_other.set(1);
        assert_eq!(runs.get(), 2, "the effect still reads after `detached`");

        let _ = catch_unwind(AssertUnwindSafe(|| detached(|| panic!("simulated"))));
        on_cleanup(move || ended.set(true));
    });
    owner.dispose();
    assert!(cleaned.get(), "the owner is back after a panic");
}
