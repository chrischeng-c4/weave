//! `scope_slot`: a scope that is smaller than its owner (ADR 0028).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use weave_reactive::{ScopeSlot, effect, on_cleanup, scope, scope_slot, signal};

type Log = Rc<RefCell<Vec<&'static str>>>;

fn push(log: &Log, line: &'static str) -> impl FnOnce() + 'static {
    let log = Rc::clone(log);
    move || log.borrow_mut().push(line)
}

fn taken(log: &Log) -> Vec<&'static str> {
    std::mem::take(&mut *log.borrow_mut())
}

/// A slot and the scope that owns it.
fn owned_slot() -> (ScopeSlot, weave_reactive::Scope) {
    scope(scope_slot)
}

/// Enters the slot with a scope that writes `line` when it ends.
fn enter_named(slot: ScopeSlot, log: &Log, line: &'static str) {
    slot.enter(|| on_cleanup(push(log, line)));
}

#[test]
fn enter_gives_the_result_of_the_function() {
    let (slot, owner) = owned_slot();
    assert_eq!(slot.enter(|| 7), Some(7));
    owner.dispose();
}

#[test]
fn enter_ends_the_scope_before_it_runs_the_new_function() {
    let log = Log::default();
    let (slot, owner) = owned_slot();
    enter_named(slot, &log, "first ends");
    slot.enter(|| {
        log.borrow_mut().push("second runs");
        on_cleanup(push(&log, "second ends"));
    });
    assert_eq!(taken(&log), ["first ends", "second runs"]);
    owner.dispose();
    assert_eq!(taken(&log), ["second ends"]);
}

#[test]
fn clear_ends_the_scope_one_time() {
    let log = Log::default();
    let (slot, owner) = owned_slot();
    slot.clear();
    enter_named(slot, &log, "ends");
    slot.clear();
    slot.clear();
    assert_eq!(taken(&log), ["ends"]);
    enter_named(slot, &log, "a new one ends");
    owner.dispose();
    assert_eq!(taken(&log), ["a new one ends"]);
}

#[test]
fn the_effects_of_an_ended_scope_do_not_run_again() {
    let (slot, owner) = owned_slot();
    let (value, set_value) = signal(1);
    let seen = Rc::new(RefCell::new(Vec::new()));
    let watch = |name: &'static str| {
        let seen = Rc::clone(&seen);
        move || effect(move || seen.borrow_mut().push((name, value.get())))
    };
    slot.enter(watch("first"));
    slot.enter(watch("second"));
    set_value.set(2);
    slot.clear();
    set_value.set(3);
    assert_eq!(
        *seen.borrow(),
        [("first", 1), ("second", 1), ("second", 2)]
    );
    owner.dispose();
}

/// An event handler calls `enter` outside any scope.
#[test]
fn the_end_of_the_owner_ends_the_scope_and_a_later_enter_does_nothing() {
    let log = Log::default();
    let (slot, owner) = owned_slot();
    enter_named(slot, &log, "ends with the owner");
    assert!(taken(&log).is_empty());
    owner.dispose();
    assert_eq!(taken(&log), ["ends with the owner"]);

    let ran = Cell::new(false);
    assert_eq!(slot.enter(|| ran.set(true)), None);
    assert!(!ran.get());
    slot.clear();
}

/// Cleanups run newest first: one that is older than the slot runs after the
/// slot has ended, while the owner is still being disposed.
#[test]
fn a_cleanup_that_runs_after_the_end_of_the_slot_cannot_enter_it() {
    let log = Log::default();
    let held: Rc<Cell<Option<ScopeSlot>>> = Rc::default();
    let ((), owner) = scope(|| {
        let (held_later, late) = (Rc::clone(&held), Rc::clone(&log));
        on_cleanup(move || {
            let slot = held_later.get().expect("the slot");
            if slot.enter(|| late.borrow_mut().push("ran")).is_none() {
                late.borrow_mut().push("refused");
            }
        });
        held.set(Some(scope_slot()));
    });
    owner.dispose();
    assert_eq!(taken(&log), ["refused"]);
}

#[test]
fn the_effect_that_made_the_slot_ends_it_before_it_runs_again() {
    let log = Log::default();
    let held: Rc<Cell<Option<ScopeSlot>>> = Rc::default();
    let ((), owner) = scope(|| {
        let (value, set_value) = signal(0);
        let inside = Rc::clone(&held);
        effect(move || {
            if value.get() == 0 {
                inside.set(Some(scope_slot()));
            }
        });
        let slot = held.get().expect("the slot");
        enter_named(slot, &log, "ends with the run");
        set_value.set(1);
        assert_eq!(taken(&log), ["ends with the run"]);
        assert_eq!(slot.enter(|| ()), None);
    });
    owner.dispose();
}

#[test]
fn a_cleanup_that_enters_during_enter_leaves_one_scope() {
    let log = Log::default();
    let (slot, owner) = owned_slot();
    let again = Rc::clone(&log);
    slot.enter(|| on_cleanup(move || enter_named(slot, &again, "from the cleanup ends")));
    enter_named(slot, &log, "outer ends");
    // The scope of the cleanup gives way to the one of the call that ran it.
    assert_eq!(taken(&log), ["from the cleanup ends"]);
    slot.clear();
    assert_eq!(taken(&log), ["outer ends"]);
    owner.dispose();
}

#[test]
fn a_cleanup_can_clear_and_enter_its_own_slot_during_clear() {
    let log = Log::default();
    let (slot, owner) = owned_slot();
    let again = Rc::clone(&log);
    slot.enter(|| {
        on_cleanup(move || {
            slot.clear();
            enter_named(slot, &again, "from the cleanup ends");
        });
    });
    slot.clear();
    assert!(taken(&log).is_empty());
    owner.dispose();
    assert_eq!(taken(&log), ["from the cleanup ends"]);
}

#[test]
fn a_function_that_enters_its_own_slot_leaves_the_outer_scope() {
    let log = Log::default();
    let (slot, owner) = owned_slot();
    slot.enter(|| {
        on_cleanup(push(&log, "outer ends"));
        enter_named(slot, &log, "inner ends");
    });
    assert_eq!(taken(&log), ["inner ends"]);
    slot.clear();
    assert_eq!(taken(&log), ["outer ends"]);
    owner.dispose();
}

#[test]
fn a_function_that_clears_its_own_slot_leaves_its_scope() {
    let log = Log::default();
    let (slot, owner) = owned_slot();
    slot.enter(|| {
        slot.clear();
        on_cleanup(push(&log, "ends"));
    });
    assert!(taken(&log).is_empty());
    slot.clear();
    assert_eq!(taken(&log), ["ends"]);
    owner.dispose();
}

/// The scope that gives way at the end of `enter` runs its cleanups then, and
/// one of them enters the slot again. No scope may be left without an owner.
#[test]
fn a_cleanup_of_the_inner_scope_that_enters_again_leaves_no_scope_behind() {
    let log = Log::default();
    let (slot, owner) = owned_slot();
    let outer = Rc::clone(&log);
    slot.enter(|| {
        on_cleanup(push(&outer, "outer ends"));
        let again = Rc::clone(&outer);
        slot.enter(|| on_cleanup(move || enter_named(slot, &again, "last ends")));
    });
    // The cleanup is the last call, so its scope takes the place of the outer one.
    assert_eq!(taken(&log), ["outer ends"]);
    owner.dispose();
    assert_eq!(taken(&log), ["last ends"]);
}

#[test]
fn a_cleanup_of_the_inner_scope_that_clears_the_slot_ends_the_outer_one() {
    let log = Log::default();
    let (slot, owner) = owned_slot();
    slot.enter(|| {
        on_cleanup(push(&log, "outer ends"));
        slot.enter(|| on_cleanup(move || slot.clear()));
    });
    assert_eq!(taken(&log), ["outer ends"]);
    owner.dispose();
    assert!(taken(&log).is_empty());
}

#[test]
fn a_function_that_ends_the_owner_gets_its_result_and_its_scope_ends() {
    let log = Log::default();
    let (slot, owner) = owned_slot();
    let result = slot.enter(|| {
        on_cleanup(push(&log, "ends"));
        owner.dispose();
        3
    });
    assert_eq!(result, Some(3));
    assert_eq!(taken(&log), ["ends"]);
    assert_eq!(slot.enter(|| ()), None);
}

#[test]
fn a_signal_read_in_enter_does_not_subscribe_the_calling_effect() {
    let runs = Rc::new(Cell::new(0));
    let ((), owner) = scope(|| {
        let slot = scope_slot();
        let (inside, set_inside) = signal(0);
        let (in_cleanup, set_in_cleanup) = signal(0);
        slot.enter(|| {
            on_cleanup(move || {
                in_cleanup.get();
            });
        });
        let counted = Rc::clone(&runs);
        effect(move || {
            counted.set(counted.get() + 1);
            slot.enter(|| inside.get());
        });
        set_inside.set(1);
        set_in_cleanup.set(1);
    });
    assert_eq!(runs.get(), 1);
    owner.dispose();
}

#[test]
fn a_slot_in_the_scope_of_a_slot_ends_with_it() {
    let log = Log::default();
    let (dialog, owner) = owned_slot();
    let part = dialog.enter(scope_slot).expect("the dialog opens");
    enter_named(part, &log, "part ends");
    dialog.clear();
    assert_eq!(taken(&log), ["part ends"]);
    assert_eq!(part.enter(|| ()), None);
    owner.dispose();
}

/// As a signal made outside a scope, it stays as long as the thread.
#[test]
fn a_slot_made_outside_a_scope_holds_one_scope_and_never_ends() {
    let log = Log::default();
    let slot = scope_slot();
    enter_named(slot, &log, "first ends");
    enter_named(slot, &log, "second ends");
    slot.clear();
    assert_eq!(taken(&log), ["first ends", "second ends"]);
}
