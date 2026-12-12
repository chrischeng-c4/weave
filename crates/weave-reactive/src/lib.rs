//! Signals, effects and scopes.
//!
//! The runtime is thread-local. A signal is a small `Copy` handle to a value in
//! that runtime. An effect is a function that runs again when a signal it read
//! changes. A scope owns the signals and effects made inside it.

mod effect;
mod runtime;
mod scope;
mod signal;

pub use effect::{effect, on_cleanup, untrack};
pub use scope::{Scope, scope};
pub use signal::{ReadSignal, WriteSignal, signal};
