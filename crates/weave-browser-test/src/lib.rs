//! Browser tests of weave. Only tests use this crate.
//!
//! [`TestServer`] serves a router on a free local port. [`Page`] is one tab of
//! its own headless browser, with its own empty profile. The variable
//! `WEAVE_BROWSER` chooses it: `chromium`, the default, or `firefox`.
//!
//! A marker says which browsers a test needs: `#[ignore = "needs Chromium"]`,
//! `#[ignore = "needs Chromium or Firefox"]` or
//! `#[ignore = "needs any browser"]`. So `cargo test` passes on a machine
//! without a browser. CI runs these tests with `scripts/check-browser.py`.
//! There, a missing browser is a failure.

mod bidi;
mod cdp;
mod clock;
mod driver;
mod page;
mod process;
mod record;
mod server;
mod web_socket;

pub use clock::CLOCK;
pub use page::Page;
pub use record::{PostRule, Request};
pub use server::TestServer;
