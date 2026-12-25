//! End-to-end Chromium tests for Weave v0.4:
//! 1. True hydration (`===` DOM identity, preserved focus and typed text).
//! 2. `<Show>` / `show(...)` branch toggling with scope & listener disposal.
//! 3. Keyed `<For>` add, reorder, and remove preserving untouched DOM nodes (`===`).
//! 4. Cross-island `shared_signal` reactivity across two `<weave-island>`s.
//! 5. Fallback and cleanup after a mismatch in a partly hydrated keyed list.
//! 6. Form submissions on a page with a hydrated island.
//! 7. Opting a single form into navigation when its response introduces an island.
//! 8. Streaming SSR with `<Suspense>` (ADR 0018).
//!
//! Run with:
//! `CARGO_TARGET_DIR=/tmp/cargo-target/weave/v04 cargo test -p hello --test v04_browser -- --include-ignored`

#[path = "v04_browser/forms.rs"]
mod forms;
#[path = "v04_browser/release.rs"]
mod release;
#[path = "v04_browser/streaming.rs"]
mod streaming;
#[path = "v04_browser/strict.rs"]
mod strict;

use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

use axum::extract::Request;
use axum::http::StatusCode;
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use tokio::sync::Notify;
use wasm_bindgen_cli_support::Bindgen;
use weave::{Csp, Security};
use weave_browser_test::{Page, TestServer};

/// Builds `hello` for `wasm32-unknown-unknown` and generates its `wasm-bindgen`
/// JS/WASM bundle once per test binary run.
fn hello_pkg_dir() -> PathBuf {
    static PKG: OnceLock<PathBuf> = OnceLock::new();
    PKG.get_or_init(|| {
        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let workspace_root = manifest_dir
            .parent()
            .and_then(|p| p.parent())
            .expect("workspace root");
        let target_dir = std::env::var_os("CARGO_TARGET_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/tmp/cargo-target/weave/v04"));

        let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
        let status = Command::new(cargo)
            .current_dir(workspace_root)
            .args([
                "build",
                "--locked",
                "-p",
                "hello",
                "--lib",
                "--target",
                "wasm32-unknown-unknown",
                "--no-default-features",
                "--features",
                "hydrate",
                "--target-dir",
            ])
            .arg(&target_dir)
            .status()
            .expect("spawn cargo build for hello wasm");
        assert!(status.success(), "cargo build for hello wasm failed");

        let wasm = target_dir
            .join("wasm32-unknown-unknown")
            .join("debug")
            .join("hello.wasm");
        assert!(
            wasm.is_file(),
            "expected wasm artifact at {}",
            wasm.display()
        );

        let pkg_dir = target_dir.join("weave").join("hello").join("pkg");
        std::fs::create_dir_all(&pkg_dir).expect("create hello pkg dir");
        // A manifest of `weave build` in this folder would hide the plain names.
        let _ = std::fs::remove_file(pkg_dir.join("weave-manifest.json"));
        Bindgen::new()
            .input_path(&wasm)
            .web(true)
            .expect("select wasm-bindgen web target")
            .out_name("hello")
            .typescript(false)
            .generate(&pkg_dir)
            .expect("wasm-bindgen generate hello pkg");
        pkg_dir
    })
    .clone()
}

struct WasmGate {
    released: AtomicBool,
    notify: Notify,
}

impl WasmGate {
    fn new(initially_released: bool) -> Arc<Self> {
        Arc::new(Self {
            released: AtomicBool::new(initially_released),
            notify: Notify::new(),
        })
    }

    fn release(&self) {
        self.released.store(true, Ordering::Release);
        self.notify.notify_waiters();
    }

    async fn wait(&self) {
        while !self.released.load(Ordering::Acquire) {
            let notified = self.notify.notified();
            if self.released.load(Ordering::Acquire) {
                return;
            }
            notified.await;
        }
    }
}

async fn start_v04(hold_wasm: bool) -> (TestServer, Page, Arc<WasmGate>) {
    let app = hello::app().package_dir(hello_pkg_dir());
    start(app, "/v04", hold_wasm).await
}

/// Serves `app` and opens `path`. With `hold_wasm`, the WASM file waits for
/// the gate.
async fn start(app: weave::App, path: &str, hold_wasm: bool) -> (TestServer, Page, Arc<WasmGate>) {
    let gate = WasmGate::new(!hold_wasm);
    let gate_mw = Arc::clone(&gate);
    let router = app
        .into_router()
        .layer(middleware::from_fn(move |req: Request, next: Next| {
            let gate = Arc::clone(&gate_mw);
            async move {
                if req.uri().path() == "/favicon.ico" {
                    return StatusCode::NO_CONTENT.into_response();
                }
                if req.uri().path().ends_with(".wasm") {
                    gate.wait().await;
                }
                let response: Response = next.run(req).await;
                response
            }
        }));
    let server = TestServer::start(router).await;
    let page = Page::open().await;
    page.goto(&server.url(path)).await;
    (server, page, gate)
}

async fn wait_hydrated(page: &Page) {
    page.wait_for(
        "HydrateLab hydrated",
        "document.getElementById('hydrate-root')?.dataset.hydrated === 'true'",
    )
    .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn true_hydration_preserves_input_identity_focus_and_typed_text() {
    let (_server, page, gate) = start_v04(true).await;

    // Confirm WASM has not hydrated yet and stash references to the exact SSR DOM nodes.
    page.expect(
        "not hydrated before wasm is released",
        "document.getElementById('hydrate-root')?.dataset.hydrated === undefined",
    )
    .await;
    page.eval(
        "window.__preRoot = document.getElementById('hydrate-root'); \
         window.__preInput = document.getElementById('hydrate-input'); \
         window.__preBump = document.getElementById('hydrate-bump');",
    )
    .await;

    // Focus the server-rendered <input> and type BEFORE hydration runs.
    page.type_into("#hydrate-input", "typed-before-wasm").await;
    page.expect(
        "input focused before hydration",
        "document.activeElement === window.__preInput",
    )
    .await;
    page.expect(
        "input has typed text before hydration",
        "window.__preInput.value === 'typed-before-wasm'",
    )
    .await;

    // Release the WASM bundle so hydration runs now.
    gate.release();
    wait_hydrated(&page).await;

    // Exact DOM identity (`===`), focus, and typed value must all survive hydration.
    page.expect(
        "root section is the exact same DOM node",
        "document.getElementById('hydrate-root') === window.__preRoot",
    )
    .await;
    page.expect(
        "input is the exact same DOM node",
        "document.getElementById('hydrate-input') === window.__preInput",
    )
    .await;
    page.expect(
        "button is the exact same DOM node",
        "document.getElementById('hydrate-bump') === window.__preBump",
    )
    .await;
    page.expect(
        "input kept focus across hydration",
        "document.activeElement === window.__preInput",
    )
    .await;
    page.expect(
        "input kept typed text across hydration",
        "window.__preInput.value === 'typed-before-wasm'",
    )
    .await;

    // Confirm event listeners & adjacent-text reactive effects attached in place are live.
    page.type_into("#hydrate-input", "live-after-wasm").await;
    page.wait_for(
        "reactive echo updated by hydrated input listener",
        "document.getElementById('hydrate-echo')?.textContent === 'live-after-wasm'",
    )
    .await;

    page.click("#hydrate-bump").await;
    page.wait_for(
        "adjacent reactive text node updated in place",
        "document.getElementById('hydrate-bump')?.textContent === 'Count: 1'",
    )
    .await;
    page.ensure(page.console().is_empty(), "no browser console errors")
        .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn show_toggles_branches_and_disposes_old_scope_and_listeners() {
    let (_server, page, gate) = start_v04(true).await;

    // Stash SSR nodes inside the initial Show branches before hydration.
    page.eval(
        "window.__preShowThen = document.getElementById('show-then'); \
         window.__preCompThen = document.getElementById('comp-then');",
    )
    .await;

    gate.release();
    wait_hydrated(&page).await;

    // Initial Show branches hydrated in place.
    page.expect(
        "show() initial branch preserved in place",
        "document.getElementById('show-then') === window.__preShowThen",
    )
    .await;
    page.expect(
        "<Show> initial branch preserved in place",
        "document.getElementById('comp-then') === window.__preCompThen",
    )
    .await;

    // Trigger click listener inside the initial branch.
    page.click("#show-action").await;
    page.wait_for(
        "click count increments to 1",
        "document.getElementById('show-clicks')?.textContent === '1'",
    )
    .await;

    // Keep a reference to the button that is about to be hidden/disposed.
    page.eval("window.__detachedAction = document.getElementById('show-action');")
        .await;

    // Toggle to fallback branch.
    page.click("#show-toggle").await;
    page.wait_for(
        "fallback branch rendered",
        "document.getElementById('show-fallback')?.textContent === 'Fallback' \
         && document.getElementById('show-then') === null \
         && document.getElementById('comp-fallback')?.textContent === 'off' \
         && document.getElementById('comp-then') === null",
    )
    .await;
    page.expect(
        "old branch scope cleanup ran once",
        "document.getElementById('show-cleanups')?.textContent === '1'",
    )
    .await;

    // Firing click on the detached button must NOT invoke the disposed listener.
    page.eval("window.__detachedAction.click();").await;
    page.expect(
        "disposed listener did not fire on detached button",
        "document.getElementById('show-clicks')?.textContent === '1'",
    )
    .await;

    // Toggle back to the `then` branch: fallback scope disposes, new button works once per click.
    page.click("#show-toggle").await;
    page.wait_for(
        "then branch restored",
        "document.getElementById('show-then') !== null \
         && document.getElementById('show-fallback') === null \
         && document.getElementById('comp-then')?.textContent === 'on' \
         && document.getElementById('comp-fallback') === null",
    )
    .await;
    page.expect(
        "fallback branch scope cleanup ran",
        "document.getElementById('show-cleanups')?.textContent === '2'",
    )
    .await;

    page.click("#show-action").await;
    page.wait_for(
        "new branch button increments count cleanly by 1",
        "document.getElementById('show-clicks')?.textContent === '2'",
    )
    .await;
    page.ensure(page.console().is_empty(), "no browser console errors")
        .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_mismatched_keyed_item_disposes_partial_branches_before_rebuilding() {
    let (_server, page, gate) = start_v04(true).await;
    // The preceding Show branch and the first row will already have mounted
    // when the second item's element fails to match its server representation.
    page.eval(
        r#"window.oldAction = document.getElementById('show-action');
           document.querySelector('#for-list li[data-id="2"]').replaceWith(document.createElement('div'));"#,
    )
    .await;
    gate.release();
    wait_hydrated(&page).await;
    page.expect(
        "only one fresh copy remains after the mismatch",
        "!window.oldAction.isConnected && document.querySelectorAll('#show-action').length === 1 \
         && document.querySelectorAll('#for-list li').length === 3",
    )
    .await;
    page.eval("window.oldAction.click()").await;
    page.click("#show-action").await;
    page.click("#for-remove").await;
    page.wait_for(
        "the fresh listener and each row cleanup run once",
        "document.getElementById('show-clicks').textContent === '1' \
         && document.getElementById('for-cleanups').textContent === '1' \
         && document.querySelectorAll('#for-list li').length === 2",
    )
    .await;
    page.ensure(page.console().is_empty(), "no stale listener errors")
        .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn for_keyed_list_adds_reorders_and_removes_preserving_dom_identity() {
    let (_server, page, gate) = start_v04(true).await;

    // Stash exact SSR <li> nodes before hydration.
    page.eval(
        "window.__li1 = document.querySelector('#for-list li[data-id=\"1\"]'); \
         window.__li2 = document.querySelector('#for-list li[data-id=\"2\"]'); \
         window.__li3 = document.querySelector('#for-list li[data-id=\"3\"]');",
    )
    .await;

    gate.release();
    wait_hydrated(&page).await;

    // All SSR <li> nodes must be preserved in place through hydration.
    page.expect(
        "keyed items hydrated in place",
        "document.querySelector('#for-list li[data-id=\"1\"]') === window.__li1 \
         && document.querySelector('#for-list li[data-id=\"2\"]') === window.__li2 \
         && document.querySelector('#for-list li[data-id=\"3\"]') === window.__li3",
    )
    .await;

    // Add item 4 ("Delta"): existing 1, 2, 3 must keep exact identity.
    page.click("#for-add").await;
    page.wait_for(
        "Delta appended",
        "[...document.querySelectorAll('#for-list li')].map(e => e.textContent).join(',') === 'Alpha,Beta,Gamma,Delta'",
    )
    .await;
    page.eval("window.__li4 = document.querySelector('#for-list li[data-id=\"4\"]');")
        .await;
    page.expect(
        "existing nodes kept identity on add",
        "document.querySelector('#for-list li[data-id=\"1\"]') === window.__li1 \
         && document.querySelector('#for-list li[data-id=\"2\"]') === window.__li2 \
         && document.querySelector('#for-list li[data-id=\"3\"]') === window.__li3",
    )
    .await;

    // Reverse list: order becomes Delta,Gamma,Beta,Alpha and ALL 4 nodes keep exact identity.
    page.click("#for-reverse").await;
    page.wait_for(
        "list reversed",
        "[...document.querySelectorAll('#for-list li')].map(e => e.textContent).join(',') === 'Delta,Gamma,Beta,Alpha'",
    )
    .await;
    page.expect(
        "all 4 nodes kept exact identity across reorder",
        "document.querySelector('#for-list li[data-id=\"1\"]') === window.__li1 \
         && document.querySelector('#for-list li[data-id=\"2\"]') === window.__li2 \
         && document.querySelector('#for-list li[data-id=\"3\"]') === window.__li3 \
         && document.querySelector('#for-list li[data-id=\"4\"]') === window.__li4",
    )
    .await;
    page.expect(
        "no cleanups ran during add/reorder",
        "document.getElementById('for-cleanups')?.textContent === '0'",
    )
    .await;

    // Remove item 2 ("Beta"): 4, 3, 1 keep exact identity and item 2's cleanup runs.
    page.click("#for-remove").await;
    page.wait_for(
        "Beta removed",
        "[...document.querySelectorAll('#for-list li')].map(e => e.textContent).join(',') === 'Delta,Gamma,Alpha'",
    )
    .await;
    page.expect(
        "remaining nodes kept exact identity after remove",
        "document.querySelector('#for-list li[data-id=\"4\"]') === window.__li4 \
         && document.querySelector('#for-list li[data-id=\"3\"]') === window.__li3 \
         && document.querySelector('#for-list li[data-id=\"1\"]') === window.__li1 \
         && document.querySelector('#for-list li[data-id=\"2\"]') === null",
    )
    .await;
    page.expect(
        "removed item's scope cleanup ran once",
        "document.getElementById('for-cleanups')?.textContent === '1'",
    )
    .await;
    page.ensure(page.console().is_empty(), "no browser console errors")
        .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn shared_signal_syncs_two_separate_islands_in_the_browser() {
    let (_server, page, _gate) = start_v04(false).await;
    wait_hydrated(&page).await;

    // Verify they really are two separate `<weave-island>` elements.
    page.expect(
        "two distinct weave-island elements exist",
        "document.querySelector('weave-island[data-name=\"SharedSender\"]') !== null \
         && document.querySelector('weave-island[data-name=\"SharedReceiver\"]') !== null \
         && document.querySelector('weave-island[data-name=\"SharedSender\"]') !== document.querySelector('weave-island[data-name=\"SharedReceiver\"]')",
    )
    .await;
    page.expect(
        "both islands start at 0",
        "document.getElementById('sender-val')?.textContent === '0' \
         && document.getElementById('receiver-val')?.textContent === '0'",
    )
    .await;

    // Click button inside SharedSender twice; SharedReceiver must update live.
    page.click("#shared-inc").await;
    page.wait_for(
        "both islands synced to 1",
        "document.getElementById('sender-val')?.textContent === '1' \
         && document.getElementById('receiver-val')?.textContent === '1'",
    )
    .await;

    page.click("#shared-inc").await;
    page.wait_for(
        "both islands synced to 2",
        "document.getElementById('sender-val')?.textContent === '2' \
         && document.getElementById('receiver-val')?.textContent === '2'",
    )
    .await;
    page.ensure(page.console().is_empty(), "no browser console errors")
        .await;
}

// ---------------------------------------------------------------------------
// Islands after an enhanced form replaces `<main>` (issue #38).

const PROBE: &str = "#swap-count";
const SEND: &str = "#enhanced button";

async fn start_swap(path: &str) -> (TestServer, Page) {
    let pkg_dir = hello_pkg_dir();
    let router = hello::app()
        .security(Security::new().csp(Csp::new()))
        .package_dir(&pkg_dir)
        .into_router()
        .route("/favicon.ico", get(|| async { StatusCode::NO_CONTENT }));
    let server = TestServer::start(router).await;
    let page = Page::open().await;
    page.goto(&server.url(path)).await;
    (server, page)
}

/// The value of a counter of the island.
fn counter(name: &str) -> String {
    format!("Number(document.documentElement.getAttribute('data-swap-{name}') ?? 0)")
}

/// The island was mounted `mounts` times, and all but the last were disposed.
async fn expect_mounts(page: &Page, mounts: u32) {
    let (mounted, cleaned) = (counter("mounts"), counter("cleanups"));
    let condition = format!("{mounted} === {mounts} && {cleaned} === {}", mounts - 1);
    page.wait_for("one live instance of the island", &condition)
        .await;
}

/// One click updates the island, and one subscription runs.
async fn expect_live(page: &Page) {
    let runs = counter("runs");
    page.eval(&format!("window.__runs = {runs}")).await;
    page.click(PROBE).await;
    page.wait_for(
        "the click in the island",
        "document.querySelector('#swap-count')?.textContent === 'Count: 1'",
    )
    .await;
    page.expect(
        "one run of one subscription",
        &format!("{runs} === window.__runs + 1"),
    )
    .await;
}

/// Submits the enhanced form and waits until `<main>` is replaced.
async fn submit(page: &Page, word: &str) {
    page.eval("window.__main = document.querySelector('main')")
        .await;
    if !word.is_empty() {
        page.type_into("#enhanced input", word).await;
    }
    page.click(SEND).await;
    page.wait_for(
        "a new main",
        "document.querySelector('main') !== window.__main",
    )
    .await;
}

fn documents(page: &Page) -> usize {
    page.requests()
        .iter()
        .filter(|request| request.kind == "Document")
        .count()
}

/// The island is live, a swap keeps one live instance, and the old one is inert.
async fn swaps_and_stays_live(word: &str, shows: &str) {
    let (_server, page) = start_swap("/swap").await;
    expect_mounts(&page, 1).await;
    expect_live(&page).await;
    page.mark_window().await;
    page.eval("window.__old = document.querySelector('#swap-count')")
        .await;

    submit(&page, word).await;
    page.wait_for("the answer", shows).await;
    expect_mounts(&page, 2).await;
    let runs = counter("runs");
    page.eval(&format!("window.__before = {runs}; window.__old.click()"))
        .await;
    page.expect(
        "the old listener is released",
        &format!("{runs} === window.__before && window.__old.textContent === 'Count: 1'"),
    )
    .await;
    expect_live(&page).await;
    page.ensure(page.window_is_marked().await, "no full page load")
        .await;
    page.ensure(page.posts().len() == 1, "one post").await;
    page.ensure(page.violations().is_empty(), "no violation")
        .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn an_island_stays_live_after_a_422_replaces_main() {
    swaps_and_stays_live("", "document.querySelector('.problem')").await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn an_island_stays_live_after_a_followed_303_replaces_main() {
    swaps_and_stays_live("a", "document.querySelector('.notice')").await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn repeated_submissions_keep_one_live_instance() {
    let (_server, page) = start_swap("/swap").await;
    expect_mounts(&page, 1).await;
    for (mounts, word) in [(2, ""), (3, "a"), (4, ""), (5, "b")] {
        submit(&page, word).await;
        expect_mounts(&page, mounts).await;
        expect_live(&page).await;
    }
    page.ensure(page.posts().len() == 4, "four posts").await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn an_island_stays_live_after_the_whole_body_is_replaced() {
    let (_server, page) = start_swap("/swap").await;
    expect_mounts(&page, 1).await;
    // Without a `<main>` in the page, the script replaces the body.
    page.eval(
        "const main = document.querySelector('main'); const div = document.createElement('div'); \
         div.append(...main.childNodes); main.replaceWith(div)",
    )
    .await;
    page.eval("window.__main = null").await;
    page.click(SEND).await;
    page.wait_for("the answer", "document.querySelector('.problem')")
        .await;
    expect_mounts(&page, 2).await;
    expect_live(&page).await;
}

/// The page has no island, so it did not load the browser package.
async fn loads_the_islands_of_the_answer(word: &str, shows: &str) {
    let (_server, page) = start_swap("/swap_start").await;
    page.ensure(
        !page.requests().iter().any(|r| r.url.ends_with(".wasm")),
        "no browser package on a page without an island",
    )
    .await;
    page.mark_window().await;
    let loaded = documents(&page);
    submit(&page, word).await;
    page.wait_for("the answer", shows).await;
    expect_mounts(&page, 1).await;
    expect_live(&page).await;

    // The next swap uses the package that is there.
    submit(&page, "").await;
    expect_mounts(&page, 2).await;
    expect_live(&page).await;
    page.ensure(page.window_is_marked().await, "no full page load")
        .await;
    page.ensure(documents(&page) == loaded, "no second read of the answer")
        .await;
    page.ensure(page.violations().is_empty(), "no violation")
        .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_422_brings_islands_to_a_page_without_one() {
    loads_the_islands_of_the_answer("", "document.querySelector('.problem')").await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_followed_303_brings_islands_to_a_page_without_one() {
    loads_the_islands_of_the_answer("a", "location.pathname === '/swap'").await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_reload_opt_out_still_loads_a_new_page_with_a_live_island() {
    let (_server, page) = start_swap("/swap").await;
    expect_mounts(&page, 1).await;
    page.mark_window().await;
    page.click("#plain button").await;
    page.wait_for("the answer", "document.querySelector('.problem')")
        .await;
    page.ensure(!page.window_is_marked().await, "a full page load")
        .await;
    expect_mounts(&page, 1).await;
    expect_live(&page).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn an_island_outside_main_keeps_its_state_over_a_swap() {
    let (_server, page) = start_swap("/swap").await;
    expect_mounts(&page, 1).await;
    expect_live(&page).await;
    // The layout puts the whole page in `<main>`, so the test moves the live
    // island out of it.
    page.eval(
        "window.__kept = document.querySelector('weave-island'); \
         document.body.prepend(window.__kept)",
    )
    .await;
    submit(&page, "").await;
    // The new `<main>` brings a second instance. Nothing was disposed.
    let (mounts, cleanups) = (counter("mounts"), counter("cleanups"));
    page.wait_for(
        "a second instance",
        &format!("{mounts} === 2 && {cleanups} === 0"),
    )
    .await;
    page.expect(
        "the same node with its state",
        "document.querySelector('weave-island') === window.__kept \
         && window.__kept.textContent === 'Count: 1'",
    )
    .await;
    page.click("#swap-count").await;
    page.wait_for("a live island", "window.__kept.textContent === 'Count: 2'")
        .await;
}
