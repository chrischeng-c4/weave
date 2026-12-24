//! Islands for the browser tests of `event_source` (ADR 0019), of component
//! styles (ADR 0023) and of signals in Surface components (ADR 0032).

pub mod api;
mod ready;

pub use ready::mark_ready;

weave::app!();
