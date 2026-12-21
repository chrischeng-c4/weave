//! The thread-local store of signals, effects and scopes.
//!
//! Rule for this crate: never call user code while the runtime is borrowed.
//! Functions here only move data. Values that leave the store are returned as
//! [`Garbage`], so the caller drops them after the borrow ends.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet};
use std::rc::Rc;

pub(crate) type Id = u64;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum EffectKind {
    Memo,
    Effect,
}

impl EffectKind {
    fn priority(self) -> u8 {
        match self {
            Self::Memo => 0,
            Self::Effect => 1,
        }
    }
}

pub(crate) struct SignalSlot {
    pub(crate) value: Rc<RefCell<dyn Any>>,
    pub(crate) subscribers: Vec<Id>,
}

pub(crate) struct EffectSlot {
    pub(crate) run: Rc<RefCell<dyn FnMut()>>,
    pub(crate) sources: Vec<Id>,
    pub(crate) owned: Owned,
    /// The effect is about to be removed: it must not run again.
    pub(crate) stopped: bool,
    /// The effect is currently executing.
    pub(crate) running: bool,
    pub(crate) kind: EffectKind,
    /// The signal that a memo writes.
    pub(crate) output: Option<Id>,
}

/// The signals and effects that one scope or one effect made.
#[derive(Default)]
pub(crate) struct Owned {
    signals: Vec<Id>,
    effects: Vec<Id>,
    /// Cleanup functions with the id they got when they were registered.
    cleanups: Vec<(Id, Cleanup)>,
    /// One for each scope slot: the scope that is in it. Its effects stop when
    /// the effects of this owner do.
    children: Vec<Child>,
}

pub(crate) type Child = Rc<Cell<Option<Id>>>;

pub(crate) type Cleanup = Box<dyn FnOnce()>;

#[derive(Clone, Copy)]
pub(crate) enum Owner {
    Scope(Id),
    Effect(Id),
}

/// Slots removed from the store. Drop it outside of [`with`].
#[derive(Default)]
pub(crate) struct Garbage {
    signals: Vec<SignalSlot>,
    effects: Vec<EffectSlot>,
}

#[derive(Default)]
pub(crate) struct Runtime {
    next_id: Id,
    pub(crate) signals: HashMap<Id, SignalSlot>,
    pub(crate) effects: HashMap<Id, EffectSlot>,
    scopes: HashMap<Id, Owned>,
    /// The effect that is running now. A signal read subscribes it.
    pub(crate) observer: Option<Id>,
    /// The scope or effect that owns what is made now.
    pub(crate) owner: Option<Owner>,
    /// Number of active nested `batch` calls on this thread.
    pub(crate) batch_depth: usize,
    /// True while draining pending effects.
    pub(crate) flushing: bool,
    /// Number of `with` calls that borrow a signal now. Effects wait for them.
    pub(crate) reading: usize,
    /// Number of `update` closures that run now. Effects and memos wait.
    pub(crate) updating: usize,
    /// Deferred effects ordered by `(kind.priority(), id)` so memos settle
    /// before regular effects and earlier nodes settle before later ones.
    pending_heap: BinaryHeap<Reverse<(u8, Id)>>,
    pending_set: HashSet<Id>,
}

thread_local! {
    static RUNTIME: RefCell<Runtime> = RefCell::new(Runtime::default());
}

pub(crate) fn with<R>(f: impl FnOnce(&mut Runtime) -> R) -> R {
    RUNTIME.with(|runtime| f(&mut runtime.borrow_mut()))
}

impl Runtime {
    fn new_id(&mut self) -> Id {
        self.next_id += 1;
        self.next_id
    }

    fn owned_mut(&mut self) -> Option<&mut Owned> {
        self.owned_mut_of(self.owner)
    }

    fn owned_mut_of(&mut self, owner: Option<Owner>) -> Option<&mut Owned> {
        match owner? {
            Owner::Scope(id) => self.scopes.get_mut(&id),
            Owner::Effect(id) => self.effects.get_mut(&id).map(|slot| &mut slot.owned),
        }
    }

    pub(crate) fn insert_signal(&mut self, value: Rc<RefCell<dyn Any>>) -> Id {
        self.insert_signal_in(value, self.owner)
    }

    pub(crate) fn insert_signal_in(
        &mut self,
        value: Rc<RefCell<dyn Any>>,
        owner: Option<Owner>,
    ) -> Id {
        let id = self.new_id();
        let slot = SignalSlot {
            value,
            subscribers: Vec::new(),
        };
        self.signals.insert(id, slot);
        if let Some(owned) = self.owned_mut_of(owner) {
            owned.signals.push(id);
        }
        id
    }

    pub(crate) fn insert_effect(&mut self, run: Rc<RefCell<dyn FnMut()>>, kind: EffectKind) -> Id {
        let id = self.new_id();
        if let Some(owned) = self.owned_mut() {
            owned.effects.push(id);
        }
        let slot = EffectSlot {
            run,
            sources: Vec::new(),
            owned: Owned::default(),
            stopped: false,
            running: false,
            kind,
            output: None,
        };
        self.effects.insert(id, slot);
        id
    }

    /// Adds a cleanup to the running scope or effect. Gives it back when there is none.
    pub(crate) fn insert_cleanup(&mut self, cleanup: Cleanup) -> Option<Cleanup> {
        let id = self.new_id();
        match self.owned_mut() {
            Some(owned) => {
                owned.cleanups.push((id, cleanup));
                None
            }
            None => Some(cleanup),
        }
    }

    /// Adds a scope slot to the running scope or effect.
    pub(crate) fn insert_child(&mut self, child: Child) {
        if let Some(owned) = self.owned_mut() {
            owned.children.push(child);
        }
    }

    /// Queues all live, non-running subscribers of `signal_id` for execution.
    pub(crate) fn enqueue_subscribers(&mut self, signal_id: Id) {
        let Some(subscribers) = self
            .signals
            .get(&signal_id)
            .map(|slot| slot.subscribers.clone())
        else {
            return;
        };
        for id in subscribers {
            let Some(slot) = self.effects.get(&id) else {
                continue;
            };
            if slot.stopped || slot.running {
                continue;
            }
            if self.pending_set.insert(id) {
                self.pending_heap.push(Reverse((slot.kind.priority(), id)));
            }
        }
    }

    /// The next effect that may run now. While a signal is read, only memos
    /// run, and not a memo whose own value is borrowed.
    pub(crate) fn pop_pending(&mut self) -> Option<Id> {
        if self.updating > 0 {
            return None;
        }
        let reading = self.reading > 0;
        let mut waiting = Vec::new();
        let mut found = None;
        while let Some(&Reverse((priority, id))) = self.pending_heap.peek() {
            if reading && priority != EffectKind::Memo.priority() {
                break;
            }
            self.pending_heap.pop();
            if !self.pending_set.contains(&id) {
                continue;
            }
            if reading && self.output_is_borrowed(id) {
                waiting.push(Reverse((priority, id)));
                continue;
            }
            self.pending_set.remove(&id);
            found = Some(id);
            break;
        }
        self.pending_heap.extend(waiting);
        found
    }

    fn output_is_borrowed(&self, effect: Id) -> bool {
        self.effects
            .get(&effect)
            .and_then(|slot| slot.output)
            .and_then(|output| self.signals.get(&output))
            .is_some_and(|signal| signal.value.try_borrow_mut().is_err())
    }

    /// Records that the running memo writes `signal`.
    pub(crate) fn set_output(&mut self, signal: Id) {
        if let Some(slot) = self.observer.and_then(|id| self.effects.get_mut(&id)) {
            slot.output = Some(signal);
        }
    }

    pub(crate) fn has_pending(&self) -> bool {
        !self.pending_set.is_empty()
    }

    pub(crate) fn clear_pending(&mut self) {
        self.pending_heap.clear();
        self.pending_set.clear();
    }

    /// Stops every effect that an owner owns, nested ones too: they leave the
    /// signals they read, and they do not run again. The owner itself is not
    /// stopped. The effects stay in the store until they are removed.
    fn stop_owned(&mut self, owner: Owner) {
        let owned = match owner {
            Owner::Scope(id) => self.scopes.get(&id),
            Owner::Effect(id) => self.effects.get(&id).map(|slot| &slot.owned),
        };
        let Some(owned) = owned else {
            return;
        };
        let effects = owned.effects.clone();
        let children = owned.children.clone();
        self.stop_effects(&effects);
        self.stop_children(&children);
    }

    fn stop_children(&mut self, children: &[Child]) {
        for id in children.iter().filter_map(|child| child.get()) {
            self.stop_owned(Owner::Scope(id));
        }
    }

    fn stop_effects(&mut self, effects: &[Id]) {
        for id in effects {
            let Some(slot) = self.effects.get_mut(id) else {
                continue;
            };
            slot.stopped = true;
            let sources = std::mem::take(&mut slot.sources);
            let inner = slot.owned.effects.clone();
            let children = slot.owned.children.clone();
            self.unsubscribe(*id, &sources);
            self.stop_effects(&inner);
            self.stop_children(&children);
        }
    }

    /// Stops the effects of an owner, then takes the cleanups of the owner and
    /// of everything it owns. The newest comes first.
    pub(crate) fn take_cleanups(&mut self, owner: Owner) -> Vec<Cleanup> {
        self.stop_owned(owner);
        let mut found = Vec::new();
        let owned = match owner {
            Owner::Scope(id) => self.scopes.get_mut(&id),
            Owner::Effect(id) => self.effects.get_mut(&id).map(|slot| &mut slot.owned),
        };
        let Some(owned) = owned else {
            return Vec::new();
        };
        found.append(&mut owned.cleanups);
        let effects = owned.effects.clone();
        self.collect_cleanups(&effects, &mut found);
        found.sort_by_key(|(id, _)| std::cmp::Reverse(*id));
        found.into_iter().map(|(_, cleanup)| cleanup).collect()
    }

    fn collect_cleanups(&mut self, effects: &[Id], found: &mut Vec<(Id, Cleanup)>) {
        for id in effects {
            let Some(slot) = self.effects.get_mut(id) else {
                continue;
            };
            found.append(&mut slot.owned.cleanups);
            let inner = slot.owned.effects.clone();
            self.collect_cleanups(&inner, found);
        }
    }

    pub(crate) fn insert_scope(&mut self) -> Id {
        let id = self.new_id();
        self.scopes.insert(id, Owned::default());
        id
    }

    /// Records that the running effect read `signal`.
    pub(crate) fn track(&mut self, signal: Id) {
        let Some(observer) = self.observer else {
            return;
        };
        let (Some(signal_slot), Some(effect_slot)) = (
            self.signals.get_mut(&signal),
            self.effects.get_mut(&observer),
        ) else {
            return;
        };
        if effect_slot.stopped {
            return;
        }
        if !signal_slot.subscribers.contains(&observer) {
            signal_slot.subscribers.push(observer);
            effect_slot.sources.push(signal);
        }
    }

    /// Prepares an effect for its next run: it forgets its sources and
    /// removes everything the last run made.
    pub(crate) fn reset_effect(&mut self, id: Id, garbage: &mut Garbage) {
        let Some(slot) = self.effects.get_mut(&id) else {
            return;
        };
        let sources = std::mem::take(&mut slot.sources);
        let owned = std::mem::take(&mut slot.owned);
        self.unsubscribe(id, &sources);
        self.remove_owned(owned, garbage);
    }

    pub(crate) fn remove_scope(&mut self, id: Id, garbage: &mut Garbage) {
        if let Some(owned) = self.scopes.remove(&id) {
            self.remove_owned(owned, garbage);
        }
    }

    pub(crate) fn has_signal(&self, id: Id) -> bool {
        self.signals.contains_key(&id)
    }

    pub(crate) fn remove_signals(
        &mut self,
        ids: impl IntoIterator<Item = Id>,
        garbage: &mut Garbage,
    ) {
        for id in ids {
            if let Some(slot) = self.signals.remove(&id) {
                garbage.signals.push(slot);
            }
        }
    }

    fn unsubscribe(&mut self, effect: Id, sources: &[Id]) {
        for source in sources {
            if let Some(slot) = self.signals.get_mut(source) {
                slot.subscribers.retain(|subscriber| *subscriber != effect);
            }
        }
    }

    fn remove_owned(&mut self, owned: Owned, garbage: &mut Garbage) {
        for id in owned.effects {
            if let Some(mut slot) = self.effects.remove(&id) {
                let sources = std::mem::take(&mut slot.sources);
                let inner = std::mem::take(&mut slot.owned);
                self.unsubscribe(id, &sources);
                self.remove_owned(inner, garbage);
                garbage.effects.push(slot);
            }
        }
        for id in owned.signals {
            if let Some(slot) = self.signals.remove(&id) {
                garbage.signals.push(slot);
            }
        }
    }
}

#[cfg(test)]
mod tests;
