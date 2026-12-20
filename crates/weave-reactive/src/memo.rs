//! Reactive derived signals that only notify downstream readers when the
//! computed value changes.

use std::cell::Cell;
use std::rc::Rc;

use crate::effect;
use crate::runtime::{self, EffectKind};
use crate::signal::{self, ReadSignal, WriteSignal};

type SignalPair<T> = (ReadSignal<T>, WriteSignal<T>);

/// Makes a derived read-only signal computed from `compute`.
///
/// `compute` runs immediately to produce the initial value and again whenever
/// any signal it read changes. Downstream effects and memos reading the
/// returned [`ReadSignal`] only run when the newly computed value differs
/// (`!=`) from the previous value.
///
/// The current scope or effect owns both the derived signal and its internal
/// recomputation effect.
pub fn memo<T: Clone + PartialEq + 'static>(compute: impl Fn() -> T + 'static) -> ReadSignal<T> {
    let outer_owner = runtime::with(|runtime| runtime.owner);
    let handle: Rc<Cell<Option<SignalPair<T>>>> = Rc::new(Cell::new(None));
    let handle_in_effect = Rc::clone(&handle);
    effect::spawn_effect(
        move || {
            let next = compute();
            match handle_in_effect.get() {
                None => {
                    let pair = signal::signal_in_owner(next, outer_owner);
                    handle_in_effect.set(Some(pair));
                    runtime::with(|runtime| runtime.set_output(pair.0.id()));
                }
                Some((read, write)) => {
                    let changed = read.with_untracked(|current| *current != next);
                    if changed {
                        write.set(next);
                    }
                }
            }
        },
        EffectKind::Memo,
    );
    handle
        .get()
        .expect("memo effect runs synchronously on creation")
        .0
}
