//! The build-script half of weave.
//!
//! The `build.rs` of an app calls [`generate`]. It reads `src/routes` and
//! `src/islands` and writes `weave_app.rs` into `OUT_DIR`. The macro
//! `weave::app!()` includes that file.

mod emit;
mod generate;
mod route;
mod scan;

pub use generate::{generate, generate_to_string};
pub use route::{Segment, pattern, segment};
