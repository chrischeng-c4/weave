//! Exercise responsive navigation and the actual island actions in the same tab.
use super::md3_ux::verify_edge_anchored_menu_viewport_flip;
use super::support::build_wasm_pkg;
use weave_browser_test::{Page, TestServer};

async fn check_layout(page: &Page, width: u32) {
    page.wait_for(
        &format!("usable console at {width}px"),
        r#"(() => {
            const main = document.querySelector('.sm-scaffold__main').getBoundingClientRect();
            const rail = document.getElementById('console-rail');
            const bar = document.getElementById('console-nav-bar');
            const [shown, hidden] = matchMedia('(max-width: 56rem)').matches ? [bar, rail] : [rail, bar];
            return document.documentElement.scrollWidth === innerWidth
                && main.width >= innerWidth * 0.8 && main.left >= 0 && main.right <= innerWidth
                && shown.getClientRects().length && !hidden.getClientRects().length
                && document.getElementById('console-drawer-btn').getClientRects().length
                && ['/console', '/feedback', '/'].every(path =>
                    shown.querySelector('a[href="/demo-platform' + path + '"]')?.getClientRects().length);
        })()"#,
    ).await;
}

#[tokio::test]
#[ignore = "needs Chromium"]
async fn compact_console_keeps_navigation_and_islands_usable_across_resizes() {
    let app = surface_showcase::server::server_with_base_path("/demo-platform")
        .package_dir(build_wasm_pkg());
    let server = TestServer::start(app.into_router()).await;
    let page = Page::open().await;
    page.set_viewport(320, 760).await;
    page.goto(&server.url("/demo-platform/console")).await;
    page.wait_for(
        "the console scripts",
        "customElements.get('surface-tabs') && document.querySelector('#island-controls-root')?.dataset.hydrated === 'true'",
    ).await;
    check_layout(&page, 320).await;
    verify_edge_anchored_menu_viewport_flip(&page).await;
    page.click("#console-drawer-btn").await;
    page.wait_for(
        "the compact layout still opens its drawer",
        "document.getElementById('console-drawer').dataset.smOpen === 'true'",
    )
    .await;
    page.press("Escape").await;
    page.wait_for(
        "Escape closes the drawer and restores focus",
        "document.getElementById('console-drawer').dataset.smOpen === 'false' && document.activeElement.id === 'console-drawer-btn'",
    ).await;
    page.click("#filter-critical").await;
    page.wait_for(
        "the shared filter",
        "document.getElementById('shared-filter-value').textContent.trim() === 'critical'",
    )
    .await;
    page.mark_window().await;
    for width in [1280, 768, 390, 320, 1280] {
        page.set_viewport(width, 760).await;
        check_layout(&page, width).await;
        if width == 390 {
            page.click("#console-tabs-tab-controls").await;
            page.wait_for(
                "the controls tab",
                "!document.getElementById('console-tabs-panel-controls').hidden",
            )
            .await;
            page.press("ArrowLeft").await;
            page.wait_for(
                "keyboard focus returned to the overview",
                "document.activeElement.id === 'console-tabs-tab-overview' && !document.getElementById('console-tabs-panel-overview').hidden",
            ).await;
            page.click("#console-table-select-all").await;
            page.wait_for(
                "selection under the compact layout",
                "document.getElementById('row-sel-1').checked && document.getElementById('row-sel-2').checked",
            ).await;
        }
    }
    assert!(page.window_is_marked().await);
    page.expect(
        "selection and signals survive resizing",
        "document.getElementById('row-sel-1').checked && document.getElementById('shared-filter-value').textContent.trim() === 'critical'",
    ).await;
    page.ensure(page.violations().is_empty(), "no CSP violations")
        .await;
    page.ensure(page.console().is_empty(), "no browser errors")
        .await;
    page.set_viewport(390, 760).await;
    check_layout(&page, 390).await;
    page.click("#nb-feedback").await;
    page.wait_for(
        "the bottom bar navigates under the base path",
        "location.pathname === '/demo-platform/feedback' && document.readyState === 'complete'",
    )
    .await;
}
