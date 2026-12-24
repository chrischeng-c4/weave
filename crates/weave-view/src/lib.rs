//! The view tree of weave.
//!
//! A page or a component returns a [`View`]. On the server [`render`] writes
//! it as HTML. In the browser `mount_islands` builds DOM nodes from it.

mod control;
#[cfg(target_arch = "wasm32")]
mod dom;
mod escape;
mod event;
mod head;
mod into_view;
mod island;
#[cfg(any(test, target_arch = "wasm32"))]
mod keyed_order;
mod render;
#[cfg(not(target_arch = "wasm32"))]
mod shell;
mod style;
mod suspense;
mod view;

pub use control::{
    Condition, For, ForChildren, ForEach, ForKey, ForProps, ForView, Show, ShowFallback, ShowProps,
    ShowView, show,
};
#[cfg(target_arch = "wasm32")]
pub use dom::{Mounted, mount, mount_islands, mount_islands_with_handles, mount_owned};
pub use event::Event;
pub use head::{Head, HeadProps, take_head};
pub use into_view::{IntoAttr, IntoView};
pub use island::{IslandEntry, island, island_from_json};
#[cfg(not(target_arch = "wasm32"))]
#[doc(hidden)]
pub use render::{Boundary, Streamed, in_island, render_part, render_streamed};
pub use render::{Rendered, render, render_with_head, render_with_head_bare_islands};
#[cfg(not(target_arch = "wasm32"))]
#[doc(hidden)]
pub use shell::{Region, Shell, Tag};
pub use style::{Class, ClassList, IntoClass, StyleSheet};
#[cfg(not(target_arch = "wasm32"))]
#[doc(hidden)]
pub use suspense::{ContentFuture, PART_FAILED, SuspenseView, boundaries, content_of};
pub use suspense::{IntoContent, Suspense, SuspenseContent, SuspenseProps, SuspenseSlot};
pub use view::{AttrValue, DomElement, Element, View, el};
