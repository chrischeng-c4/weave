pub mod api;
#[cfg(feature = "ssr")]
pub mod security;
#[cfg(feature = "ssr")]
pub mod server;
#[cfg(feature = "ssr")]
pub mod showcase;
#[cfg(feature = "ssr")]
pub mod store;

weave::app!();
