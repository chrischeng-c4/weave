//! Browser tests of weave. Only tests use this crate.
//!
//! [`TestServer`] serves a router on a free local port. [`Page`] is one tab of
//! its own headless Chromium, with its own empty profile.
//!
//! A test that needs Chromium has `#[ignore = "needs Chromium"]`, so that
//! `cargo test` passes on a machine without a browser. CI runs these tests with
//! `--include-ignored`. There, a missing browser is a failure.

mod bidi;
mod cdp;
mod clock;
mod driver;
mod page;
mod record;
mod server;

pub use clock::CLOCK;
pub use page::Page;
pub use record::{PostRule, Request};
pub use server::TestServer;
