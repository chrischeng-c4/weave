//! The view tree of weave.
//!
//! A page or a component returns a [`View`]. On the server [`render`] writes
//! it as HTML. In the browser `mount_islands` builds DOM nodes from it.

#[cfg(target_arch = "wasm32")]
mod dom;
mod escape;
mod event;
mod into_view;
mod island;
mod render;
mod view;

#[cfg(target_arch = "wasm32")]
pub use dom::{mount, mount_islands};
pub use event::Event;
pub use into_view::{IntoAttr, IntoView};
pub use island::{IslandEntry, island, island_from_json};
pub use render::{Rendered, render};
pub use view::{AttrValue, Element, View, el};
