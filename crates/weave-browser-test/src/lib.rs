//! Browser tests of weave. Only tests use this crate.
//!
//! [`TestServer`] serves a router on a free local port. [`Page`] is one tab of
//! its own headless browser, with its own empty profile.
//! [`TestServer::watch`] and [`Page::open_basic`] are for a test that runs in
//! any browser (ADR 0029).
//! The variable
//! `WEAVE_BROWSER` chooses it: `chromium`, the default, `firefox` or `safari`.
//! Safari starts only when `CI` is set, and has only the pages of
//! [`Page::open_basic`].
//!
//! At most `WEAVE_BROWSER_LIMIT` tests on the computer have a browser at the
//! same time, and a browser ends when its test program ends (ADR 0034).
//!
//! A marker says which browsers a test needs: `#[ignore = "needs Chromium"]`,
//! `#[ignore = "needs Chromium or Firefox"]` or
//! `#[ignore = "needs any browser"]`. So `cargo test` passes on a machine
//! without a browser. CI runs these tests with `scripts/check-browser.py`.
//! There, a missing browser is a failure.

mod bidi;
mod cdp;
mod classic;
mod clock;
mod driver;
mod keys;
mod page;
mod process;
mod record;
mod server;
mod slots;
mod web_socket;

pub use clock::CLOCK;
pub use page::Page;
pub use record::{PostRule, Request};
pub use server::{PolicyReport, Received, TestServer};
