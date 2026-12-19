//! `Csp::strict_style_attributes`: the layout before hydration, islands and
//! enhanced forms, without a violation of the policy.

use weave::{Csp, Security};
use weave_browser_test::{Page, TestServer};

use super::{WasmGate, hello_pkg_dir, start, wait_hydrated};

const RULE_APPLIES: &str = "[...document.querySelectorAll('weave-island')]\
     .every(e => !e.hasAttribute('style') && getComputedStyle(e).display === 'contents')";

async fn open(
    prefix: &str,
    path: &str,
    hold_wasm: bool,
) -> (TestServer, Page, std::sync::Arc<WasmGate>) {
    let security = Security::new().csp(Csp::new().strict_style_attributes());
    let mut app = hello::app().security(security).package_dir(hello_pkg_dir());
    if !prefix.is_empty() {
        app = app.base_path_nested(prefix);
    }
    start(app, &format!("{prefix}{path}"), hold_wasm).await
}

async fn no_violation(page: &Page) {
    page.ensure(
        page.violations().is_empty(),
        &format!("no violation: {:?}", page.violations()),
    )
    .await;
    page.ensure(
        page.console().is_empty(),
        &format!("no console message: {:?}", page.console()),
    )
    .await;
}

async fn hydration(prefix: &str) {
    let (_server, page, gate) = open(prefix, "/v04", true).await;
    page.expect(
        "the layout of the server HTML, before hydration",
        &format!(
            "document.querySelector('weave-island') !== null && {RULE_APPLIES} && \
             document.getElementById('hydrate-root').dataset.hydrated === undefined"
        ),
    )
    .await;
    gate.release();
    wait_hydrated(&page).await;
    page.click("#hydrate-bump").await;
    page.wait_for(
        "the island reacts",
        "document.getElementById('hydrate-bump')?.textContent === 'Count: 1'",
    )
    .await;
    page.expect("the layout after hydration", RULE_APPLIES)
        .await;
    no_violation(&page).await;
}

/// `/swap_start` has no island. The answer to its form brings the first one.
async fn late_island(prefix: &str) {
    let (_server, page, _gate) = open(prefix, "/swap_start", false).await;
    page.mark_window().await;
    page.type_into("#enhanced input[name=word]", "hi").await;
    page.click("#enhanced button").await;
    page.wait_for(
        "the swapped island",
        "document.documentElement.getAttribute('data-swap-mounts') === '1'",
    )
    .await;
    page.click("#swap-count").await;
    page.wait_for(
        "the swapped island reacts",
        "document.getElementById('swap-count')?.textContent === 'Count: 1'",
    )
    .await;
    page.expect("the layout of the swapped island", RULE_APPLIES)
        .await;

    // A second enhanced post swaps an island for an island.
    page.click("#enhanced button").await;
    page.wait_for(
        "the island of the second answer",
        "document.documentElement.getAttribute('data-swap-mounts') === '2'",
    )
    .await;
    page.expect("the layout of the second island", RULE_APPLIES)
        .await;
    page.ensure(page.window_is_marked().await, "no full page load")
        .await;
    no_violation(&page).await;
}

async fn pure_page(prefix: &str) {
    let (_server, page, _gate) = open(prefix, "/", false).await;
    page.expect(
        "no script and no rule",
        "document.querySelector('script, style') === null",
    )
    .await;
    no_violation(&page).await;
}

#[tokio::test]
#[ignore = "needs Chromium"]
async fn strict_styles_hydrate_at_the_root() {
    hydration("").await;
}

#[tokio::test]
#[ignore = "needs Chromium"]
async fn strict_styles_hydrate_under_a_base_path() {
    hydration("/team").await;
}

#[tokio::test]
#[ignore = "needs Chromium"]
async fn strict_styles_cover_a_late_island_at_the_root() {
    late_island("").await;
}

#[tokio::test]
#[ignore = "needs Chromium"]
async fn strict_styles_cover_a_late_island_under_a_base_path() {
    late_island("/team").await;
}

#[tokio::test]
#[ignore = "needs Chromium"]
async fn strict_styles_add_nothing_to_a_pure_page() {
    pure_page("").await;
    pure_page("/team").await;
}
