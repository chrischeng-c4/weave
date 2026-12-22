pub mod api;
#[cfg(feature = "ssr")]
pub mod server;
pub mod session;

weave::app!();
