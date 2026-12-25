//! Headless Chromium E2E tests for `/demo-platform/console`:
//! - All 25 Light-DOM `<surface-*>` Custom Elements registration & upgrade
//! - Existing tabs, checkbox, text-field, table, snackbar, True Hydration & `#[server]` RPC
//! - MD3 UX contracts (delegated to `md3_ux`)

use weave::{App, Csp, Security};
use weave_browser_test::{Page, TestServer};

use crate::md3_ux::{
    verify_dialog_tooltip_escape_layer_isolation, verify_edge_anchored_menu_viewport_flip,
    verify_live_density_and_motion_controls, verify_menu_typeahead_roving_and_escape_restore,
    verify_segmented_button_roving_ux,
};
use crate::support::{build_wasm_pkg, wasm_size};

const ALL_25_CUSTOM_ELEMENTS: &[&str] = &[
    "surface-button",
    "surface-text-field",
    "surface-card",
    "surface-checkbox",
    "surface-dialog",
    "surface-menu",
    "surface-tabs",
    "surface-table",
    "surface-drawer",
    "surface-snackbar",
    "surface-icon-button",
    "surface-segmented-button",
    "surface-button-group",
    "surface-split-button",
    "surface-fab-menu",
    "surface-slider",
    "surface-scroll-field",
    "surface-search",
    "surface-sheet",
    "surface-carousel",
    "surface-list",
    "surface-tooltip",
    "surface-toolbar",
    "surface-date-picker",
    "surface-time-picker",
];

async fn verify_all_25_custom_elements_upgraded(page: &Page) {
    let tags_json = serde_json::to_string(ALL_25_CUSTOM_ELEMENTS).unwrap();
    page.wait_for(
        "all 25 Surface Light-DOM custom elements registered and upgraded",
        &format!(
            "{tags_json}.every(tag => {{\
                const ctor = customElements.get(tag);\
                const el = document.querySelector(tag);\
                return Boolean(ctor && el && el instanceof ctor);\
            }})"
        ),
    )
    .await;
}

/// The limit of issue 224. It needs no browser: the marker keeps the release
/// build in the jobs that have `wasm-opt`.
#[test]
#[ignore = "needs Chromium or Firefox"]
fn the_release_wasm_file_is_small() {
    let size = wasm_size();
    assert!(size <= 290_000, "{size} bytes");
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn console_light_dom_components_islands_and_md3_ux_under_base_path() {
    check_console(surface_showcase::server::server_with_base_path(
        "/demo-platform",
    ))
    .await;
}

/// The Surface components need no `style` attribute.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn console_has_no_violation_with_strict_style_attributes() {
    let security = Security::new().csp(Csp::new().strict_style_attributes());
    let app = surface_showcase::server::server_with_base_path("/demo-platform").security(security);
    check_console(app).await;
}

async fn check_console(app: App) {
    let pkg_dir = build_wasm_pkg();
    let app = app.package_dir(pkg_dir);
    let server = TestServer::start(app.into_router()).await;
    let page = Page::open().await;

    page.goto(&server.url("/demo-platform/console")).await;

    // 1. All 25 Light-DOM custom elements register and upgrade cleanly.
    verify_all_25_custom_elements_upgraded(&page).await;

    // 2. Existing tabs, indeterminate checkbox, text-field live counter & selectable table.
    page.click("#console-tabs-tab-controls").await;
    page.wait_for(
        "Form controls tab active",
        "document.getElementById('console-tabs-tab-controls').getAttribute('aria-selected') === 'true' \
         && !document.getElementById('console-tabs-panel-controls').hidden",
    )
    .await;
    page.expect(
        "checkbox indeterminate synced",
        "document.getElementById('console-check').indeterminate === true",
    )
    .await;
    page.type_into("#console-bio", "Hello").await;
    page.wait_for(
        "live counter updated to 5/120",
        "document.getElementById('console-bio-count')?.textContent.trim() === '5/120'",
    )
    .await;
    page.click("#console-tabs-tab-overview").await;
    page.wait_for(
        "Services tab restored",
        "!document.getElementById('console-tabs-panel-overview').hidden",
    )
    .await;
    page.click("#console-table-select-all").await;
    page.wait_for(
        "all rows selected via select-all",
        "document.getElementById('row-sel-1').checked && document.getElementById('row-sel-2').checked",
    )
    .await;
    page.click("#row-sel-1").await;
    page.wait_for(
        "select-all becomes indeterminate",
        "document.getElementById('console-table-select-all').indeterminate === true",
    )
    .await;

    // 3. New MD3 UX contracts (a)-(e).
    verify_segmented_button_roving_ux(&page).await;
    verify_menu_typeahead_roving_and_escape_restore(&page).await;
    verify_edge_anchored_menu_viewport_flip(&page).await;
    verify_dialog_tooltip_escape_layer_isolation(&page).await;
    verify_live_density_and_motion_controls(&page).await;

    // 4. Snackbar dismiss.
    page.click("#console-snackbar [data-sm-snackbar-dismiss]")
        .await;
    page.wait_for(
        "snackbar dismissed",
        "document.getElementById('console-snackbar').hidden === true",
    )
    .await;

    // 5. True Hydration, <Show>, cross-island shared_signal, <For> & #[server] RPC.
    page.wait_for(
        "islands hydrated with server DOM anchors preserved",
        "document.getElementById('island-controls-root')?.getAttribute('data-hydrated') === 'true' \
         && document.getElementById('island-summary-root')?.getAttribute('data-hydrated') === 'true' \
         && document.getElementById('shared-filter-value')?.textContent.trim() === 'all'",
    )
    .await;
    page.click("#toggle-details").await;
    page.wait_for(
        "Show renders details",
        "Boolean(document.getElementById('details-visible'))",
    )
    .await;
    page.click("#filter-critical").await;
    page.wait_for(
        "shared_signal and For filter update",
        "document.getElementById('shared-filter-value')?.textContent.trim() === 'critical' \
         && document.querySelectorAll('#notes-list .island-note-item').length === 1",
    )
    .await;
    // The Surface text field and the button follow the signals of the island.
    page.expect(
        "a Surface text field for the note",
        "Boolean(document.querySelector('surface-text-field #rpc-note-input'))",
    )
    .await;
    page.eval("window.noteInput = document.getElementById('rpc-note-input')")
        .await;
    page.type_into("#rpc-note-input", &"x".repeat(61)).await;
    page.wait_for(
        "a note that is too long has an error and cannot be sent",
        "noteInput.getAttribute('aria-invalid') === 'true' \
         && !document.getElementById('rpc-note-input-support').hidden \
         && document.getElementById('rpc-add-note').disabled",
    )
    .await;
    page.type_into("#rpc-note-input", "critical: Chromium base_path RPC")
        .await;
    page.wait_for(
        "the error goes away, in the same field with the focus",
        "noteInput.getAttribute('aria-invalid') !== 'true' \
         && document.getElementById('rpc-note-input-support').hidden \
         && !document.getElementById('rpc-add-note').disabled \
         && document.activeElement === noteInput",
    )
    .await;
    page.click("#rpc-add-note").await;
    page.wait_for(
        "#[server] add_note completes under /demo-platform",
        "document.getElementById('rpc-status')?.textContent.trim() === 'Saved via #[server]' \
         && [...document.querySelectorAll('#notes-list .island-note-item')].some(e => e.textContent.includes('Chromium base_path RPC'))",
    )
    .await;
    page.expect(
        "the saved note leaves the same field empty",
        "noteInput === document.getElementById('rpc-note-input') && noteInput.value === ''",
    )
    .await;
    let called_base_path_rpc = page
        .posts()
        .iter()
        .any(|req| req.url.contains("/demo-platform/_weave/fn/add_note"));
    page.ensure(
        called_base_path_rpc,
        "#[server] POST targeted /demo-platform/_weave/fn/add_note",
    )
    .await;

    // A note that is typed while the last one is saved stays.
    page.eval(
        "document.getElementById('rpc-add-note').click(); \
         noteInput.value = 'next note'; \
         noteInput.dispatchEvent(new Event('input', { bubbles: true }))",
    )
    .await;
    page.wait_for(
        "the save is over",
        "document.querySelectorAll('#notes-list .island-note-item').length === 3 \
         && document.getElementById('rpc-status')?.textContent.trim() === 'Saved via #[server]'",
    )
    .await;
    page.expect(
        "the next note is in the field",
        "noteInput.value === 'next note'",
    )
    .await;

    // 6. Zero console errors and zero CSP violations across all 40 families & 25 custom elements.
    page.ensure(
        page.violations().is_empty(),
        "zero CSP violations on /demo-platform/console",
    )
    .await;
    page.ensure(
        page.console().is_empty(),
        "zero console errors on /demo-platform/console",
    )
    .await;
}
