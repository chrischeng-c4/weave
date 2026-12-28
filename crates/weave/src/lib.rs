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
mod asset;
#[cfg(feature = "ssr")]
mod asset_url;
#[cfg(feature = "ssr")]
mod assets;
mod base_path;
#[cfg(feature = "ssr")]
mod compressed;
#[cfg(feature = "ssr")]
mod cookie;
#[cfg(feature = "ssr")]
mod dev;
#[cfg(feature = "ssr")]
mod document;
mod event_source;
#[cfg(feature = "ssr")]
mod forms;
#[cfg(feature = "ssr")]
mod frame;
pub mod http;
#[cfg(feature = "ssr")]
mod icon;
#[cfg(feature = "ssr")]
mod layout;
#[cfg(feature = "ssr")]
mod links;
#[cfg(feature = "ssr")]
mod metadata;
mod new_version;
#[cfg(feature = "ssr")]
mod page;
#[cfg(not(feature = "ssr"))]
mod page_stub;
#[cfg(feature = "ssr")]
mod redirect;
#[cfg(feature = "ssr")]
mod robots;
#[cfg(feature = "ssr")]
mod security;
#[cfg(feature = "ssr")]
mod serve;
mod server_fn;
#[cfg(feature = "ssr")]
mod session;
#[cfg(feature = "ssr")]
mod site;
#[cfg(feature = "ssr")]
mod sitemap;
#[cfg(feature = "ssr")]
mod static_site;
#[cfg(feature = "ssr")]
mod url;
#[cfg(feature = "ssr")]
mod version;
#[cfg(feature = "ssr")]
mod web_app;

#[cfg(feature = "ssr")]
pub use app::{App, ExportError};
pub use asset::{Asset, asset};
pub use base_path::{join_base_path, normalize_base_path};
#[cfg(feature = "ssr")]
pub use cookie::{Cookie, SameSite};
pub use event_source::{EventSource, SourceEvent, SourceState, event_source};
#[cfg(feature = "ssr")]
pub use layout::{IntoLayout, Layout};
#[cfg(feature = "ssr")]
pub use metadata::{Metadata, escape_json_ld};
pub use new_version::new_version;
#[cfg(feature = "ssr")]
pub use page::{PageRequest, PageResult, UploadedFile};
#[cfg(not(feature = "ssr"))]
pub use page_stub::PageRequest;
#[cfg(feature = "ssr")]
pub use robots::Robots;
#[cfg(feature = "ssr")]
pub use security::{Csp, Security};
#[cfg(feature = "ssr")]
pub use serve::serve;
pub use server_fn::ServerFnError;
#[cfg(feature = "ssr")]
pub use server_fn::ServerFnRoute;
#[cfg(feature = "ssr")]
pub use session::{KeyError, SessionError, Sessions, SigningKey};
#[cfg(feature = "ssr")]
pub use site::{Site, SiteError};
#[cfg(feature = "ssr")]
pub use sitemap::{Sitemap, SitemapEntry, SitemapIndex};
#[cfg(feature = "ssr")]
pub use static_site::StaticSite;
#[cfg(feature = "ssr")]
pub use version::Version;
pub use weave_async::{
    Cancel, CancelFlag, Debounce, Driver, Failure, Host, Load, Progress, Timer, Write, WriteEach,
    debounce, interval, load, testing, timeout, write, write_each,
};
pub use weave_macros::{component, island, server, styles, view};
pub use weave_reactive::{
    ReadSignal, Scope, ScopeSlot, WriteSignal, batch, effect, memo, on_cleanup,
    reset_shared_signals, scope, scope_slot, shared_signal, signal, untrack, with_shared_scope,
};
pub use weave_view::{
    AttrValue, Class, ClassList, Condition, DomElement, Element, Event, For, ForChildren, ForEach,
    ForKey, ForProps, ForView, Head, HeadProps, IntoAttr, IntoClass, IntoView, IslandEntry,
    Rendered, Show, ShowFallback, ShowProps, ShowView, StyleSheet, Suspense, SuspenseContent,
    SuspenseProps, SuspenseSlot, View, el, render, show,
};
#[cfg(target_arch = "wasm32")]
pub use weave_view::{Mounted, mount_islands_with_handles, mount_owned};
#[cfg(feature = "ssr")]
pub use web_app::{Display, WebApp};
