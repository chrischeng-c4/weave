//! Signals, effects, memos, batching and scopes.
//!
//! The runtime is thread-local. A signal is a small `Copy` handle to a value in
//! that runtime (neither `Send` nor `Sync`). An effect is a function that runs
//! again when a signal it read changes. A memo is a derived signal that only
//! notifies readers when its value changes. A scope owns the signals, memos and
//! effects made inside it. A scope slot holds one scope at a time, below the
//! scope that made the slot.

mod batch;
mod detached;
mod effect;
mod memo;
mod runtime;
mod scope;
mod scope_slot;
mod shared;
mod signal;

pub use batch::batch;
pub use detached::detached;
pub use effect::{effect, on_cleanup, untrack};
pub use memo::memo;
pub use scope::{Scope, scope};
pub use scope_slot::{ScopeSlot, scope_slot};
pub use shared::{reset_shared_signals, shared_signal, with_shared_scope};
pub use signal::{ReadSignal, WriteSignal, signal};
