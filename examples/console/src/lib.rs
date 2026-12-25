//! A console with soft navigation (ADR 0031): a shell with a menu and an event
//! stream, three pages and a sign-in page with sessions.

#[cfg(feature = "ssr")]
pub mod feed;
#[cfg(feature = "ssr")]
pub mod server;
#[cfg(feature = "ssr")]
pub mod session;
#[cfg(feature = "ssr")]
pub mod shell;
#[cfg(feature = "ssr")]
pub mod store;

weave::app!();
