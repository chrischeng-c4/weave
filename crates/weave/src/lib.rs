//! Weave: pages render on the server, only islands run in the browser.
//!
//! An app has route files below `src/routes` and island files below
//! `src/islands`. Its `build.rs` calls `weave_build::generate()`, and its
//! `lib.rs` calls [`app!`]. See `docs/architecture.md` in the repository.

#[doc(hidden)]
pub mod __private;
#[cfg(feature = "ssr")]
mod app;
mod app_macro;
#[cfg(feature = "ssr")]
mod assets;
#[cfg(feature = "ssr")]
mod cookie;
#[cfg(feature = "ssr")]
mod dev;
#[cfg(feature = "ssr")]
mod document;
#[cfg(feature = "ssr")]
mod metadata;
#[cfg(feature = "ssr")]
mod page;
#[cfg(feature = "ssr")]
mod redirect;
#[cfg(feature = "ssr")]
mod robots;
#[cfg(feature = "ssr")]
mod security;
#[cfg(feature = "ssr")]
mod serve;
#[cfg(feature = "ssr")]
mod site;
#[cfg(feature = "ssr")]
mod sitemap;
#[cfg(feature = "ssr")]
mod url;

#[cfg(feature = "ssr")]
pub use app::App;
#[cfg(feature = "ssr")]
pub use cookie::{Cookie, SameSite};
#[cfg(feature = "ssr")]
pub use metadata::Metadata;
#[cfg(feature = "ssr")]
pub use page::{PageRequest, PageResult};
#[cfg(feature = "ssr")]
pub use robots::Robots;
#[cfg(feature = "ssr")]
pub use security::{Csp, Security};
#[cfg(feature = "ssr")]
pub use serve::serve;
#[cfg(feature = "ssr")]
pub use site::{Site, SiteError};
#[cfg(feature = "ssr")]
pub use sitemap::{Sitemap, SitemapEntry};
pub use weave_macros::{component, island, view};
pub use weave_reactive::{
    ReadSignal, Scope, WriteSignal, effect, on_cleanup, scope, signal, untrack,
};
pub use weave_view::{
    AttrValue, DomElement, Element, Event, Head, HeadProps, IntoAttr, IntoView, IslandEntry,
    Rendered, View, el, render,
};
#[cfg(target_arch = "wasm32")]
pub use weave_view::{Mounted, mount_islands_with_handles, mount_owned};
