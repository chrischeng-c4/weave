//! Islands for the browser tests of `event_source` (ADR 0019) and of component
//! styles (ADR 0023).

pub mod api;
mod ready;

pub use ready::mark_ready;

weave::app!();
