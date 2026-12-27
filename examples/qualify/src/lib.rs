//! The qualification app of weave (ADR 0029, decision 14). A person opens its
//! pages on a phone or a Mac, and the browser tests open them in each browser.

#[cfg(feature = "ssr")]
pub mod server;
#[cfg(feature = "ssr")]
pub mod session;
#[cfg(feature = "ssr")]
pub mod ticks;
#[cfg(feature = "ssr")]
pub mod upload_limit;

weave::app!();
