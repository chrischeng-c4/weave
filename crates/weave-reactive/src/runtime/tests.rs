//! Teardown can leave pending work holding an old id until the next flush.
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::{EffectKind, Garbage, Owner, Runtime, with};

#[test]
fn repeated_removal_and_late_tracking_leave_other_scopes_intact() {
    let mut rt = Runtime::default();
    let mut garbage = Garbage::default();
    let scope = rt.insert_scope();
    rt.owner = Some(Owner::Scope(scope));
    let signal = rt.insert_signal(Rc::new(RefCell::new(42)));
    let effect = rt.insert_effect(Rc::new(RefCell::new(|| {})), EffectKind::Effect);
    rt.observer = Some(effect);
    rt.track(signal);
    rt.track(signal);
    assert_eq!(rt.signals[&signal].subscribers, [effect]);
    assert_eq!(rt.effects[&effect].sources, [signal]);

    rt.owner = None;
    let other = rt.insert_signal(Rc::new(RefCell::new(3)));
    // A source can be released independently of the effect that read it.
    rt.remove_signals([signal, signal], &mut garbage);
    rt.track(signal);
    assert!(!rt.has_signal(signal));
    assert_eq!(garbage.signals.len(), 1);
    assert!(rt.take_cleanups(Owner::Scope(scope)).is_empty());
    rt.track(other);
    assert!(rt.signals[&other].subscribers.is_empty());

    rt.remove_scope(scope, &mut garbage);
    rt.remove_scope(scope, &mut garbage);
    rt.reset_effect(effect, &mut garbage);
    rt.track(other);
    assert!(rt.take_cleanups(Owner::Scope(scope)).is_empty());
    assert!(rt.take_cleanups(Owner::Effect(effect)).is_empty());
    assert_eq!(garbage.effects.len(), 1);
    assert_eq!(garbage.signals.len(), 1);
    assert!(rt.has_signal(other));
    assert!(rt.signals[&other].subscribers.is_empty());
}

#[test]
fn reentry_and_a_busy_callback_do_not_disable_later_effect_runs() {
    let calls = Rc::new(Cell::new(0));
    let count = calls.clone();
    let callback = Rc::new(RefCell::new(move || {
        count.set(count.get() + 1);
        let current = with(|rt| rt.observer.unwrap());
        crate::effect::run(current);
    }));
    let (id, owner) =
        crate::scope(|| with(|rt| rt.insert_effect(callback.clone(), EffectKind::Effect)));
    let borrow = callback.borrow_mut();
    crate::effect::run(id);
    assert_eq!(calls.get(), 0);
    drop(borrow);
    crate::effect::run(id);
    crate::effect::run(id);
    assert_eq!(calls.get(), 2);

    // A cleanup may flush a pending effect after stop but before removal.
    with(|rt| rt.stop_effects(&[id]));
    crate::effect::run(id);
    owner.dispose();
    crate::effect::run(id);
    assert_eq!(calls.get(), 2);
}

#[test]
fn an_unowned_effect_outlives_an_unrelated_scope_and_continues_tracking() {
    let mut rt = Runtime::default();
    let mut garbage = Garbage::default();
    let source = rt.insert_signal(Rc::new(RefCell::new(0)));
    let global = rt.insert_effect(Rc::new(RefCell::new(|| {})), EffectKind::Effect);
    let scope = rt.insert_scope();
    rt.owner = Some(Owner::Scope(scope));
    let local = rt.insert_effect(Rc::new(RefCell::new(|| {})), EffectKind::Effect);
    for observer in [global, local] {
        rt.observer = Some(observer);
        rt.track(source);
    }
    rt.observer = None;
    rt.owner = None;
    rt.remove_scope(scope, &mut garbage);
    rt.enqueue_subscribers(source);
    assert_eq!(rt.pop_pending(), Some(global));
    assert_eq!(rt.pop_pending(), None);
    assert_eq!(rt.signals[&source].subscribers, [global]);
    assert_eq!(garbage.effects.len(), 1);
}

#[test]
fn disposing_a_partially_released_scope_collects_the_remaining_values_once() {
    let mut rt = Runtime::default();
    let mut garbage = Garbage::default();
    let owner = rt.insert_scope();
    rt.owner = Some(Owner::Scope(owner));
    let first = rt.insert_signal(Rc::new(RefCell::new(1)));
    let remaining = rt.insert_signal(Rc::new(RefCell::new(2)));
    rt.owner = None;

    rt.remove_signals([first], &mut garbage);
    assert!(rt.has_signal(remaining));
    assert_eq!(garbage.signals.len(), 1);
    rt.remove_scope(owner, &mut garbage);
    assert!(!rt.has_signal(remaining));
    assert_eq!(garbage.signals.len(), 2);
    rt.remove_scope(owner, &mut garbage);
    assert_eq!(garbage.signals.len(), 2);
}
