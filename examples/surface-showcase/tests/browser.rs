//! HTTP acceptance tests and real headless Chromium E2E tests for `surface-showcase`.
//!
//! Run non-browser HTTP checks:
//!   `cargo test -p surface-showcase --test browser`
//! Run all tests including headless Chromium UX suites:
//!   `cargo test -p surface-showcase --test browser -- --include-ignored`

#[path = "browser/console_e2e.rs"]
mod console_e2e;
#[path = "browser/feedback_e2e.rs"]
mod feedback_e2e;
#[path = "browser/http.rs"]
mod http;
#[path = "browser/md3_ux.rs"]
mod md3_ux;
#[path = "browser/responsive.rs"]
mod responsive;
#[path = "browser/support.rs"]
mod support;
