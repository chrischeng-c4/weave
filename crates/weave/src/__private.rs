//! Items for the code that the macros and `weave-build` write. Not a public API.

pub use serde;
#[cfg(target_arch = "wasm32")]
pub use wasm_bindgen;
#[cfg(target_arch = "wasm32")]
pub use weave_view::mount_islands;
pub use weave_view::{island, island_from_json};
