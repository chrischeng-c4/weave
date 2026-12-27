//! The suite that runs in every browser (ADR 0029, decision 12): one or more
//! tests for each row of the matrix that says "suite". Each page is one of
//! `Page::open_basic`, and each server one of `TestServer::watch`.
//!
//! Run with:
//! `CARGO_TARGET_DIR=/tmp/cargo-target/weave cargo test -p qualify --test suite -- --include-ignored`
//!
//! `WEAVE_BROWSER` chooses the browser.

#[path = "../common/app.rs"]
mod common;
mod cookies;
mod forms;
mod list;
mod manifest;
mod stream;
mod version;

use std::io::Write as _;
use std::time::Duration;

use axum::Router;
use weave_browser_test::{Page, TestServer};

/// A router, served and watched.
async fn watch(router: Router) -> TestServer {
    let mut server = TestServer::watch(router).await;
    server.timeout = Duration::from_secs(30);
    server
}

/// The app, served and watched, and a page of it that waits longer than the
/// standard 10 seconds: a debug build and a large file are slow.
async fn serve(router: Router) -> (TestServer, Page) {
    let server = watch(router).await;
    let mut page = Page::open_basic().await;
    page.timeout = Duration::from_secs(30);
    (server, page)
}

async fn open(path: &str) -> (TestServer, Page) {
    let (server, page) = serve(common::app("1", None).into_router()).await;
    page.goto(&server.url(path)).await;
    (server, page)
}

/// The browser of this run.
fn browser() -> String {
    std::env::var("WEAVE_BROWSER").unwrap_or_else(|_| "chromium".to_owned())
}

/// A line for the record of a run. It goes past the capture of libtest, so the
/// log has it also for a test that passes: what a browser did, and what a test
/// did not check there.
fn note(text: &str) {
    let _ = writeln!(std::io::stderr(), "{}: {text}", browser());
}
