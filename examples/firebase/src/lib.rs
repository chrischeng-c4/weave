//! An example app of weave with `weave-firebase`. The page loads Google
//! Analytics and App Check, and the island calls a route that asks for an App
//! Check token.

#[cfg(feature = "ssr")]
pub mod api;
#[cfg(feature = "ssr")]
mod settings;

weave::app!();
