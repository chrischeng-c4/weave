//! Items for the code that the macros and `weave-build` write. Not a public API.

#[cfg(not(feature = "ssr"))]
pub use crate::server_fn::call as call_server_fn;
pub use serde;
pub use serde_json;
#[cfg(target_arch = "wasm32")]
pub use wasm_bindgen;
#[cfg(target_arch = "wasm32")]
pub use weave_view::mount_islands;
pub use weave_view::{island, island_from_json};
