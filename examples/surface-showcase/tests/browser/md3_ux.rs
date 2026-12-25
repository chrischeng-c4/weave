//! Headless Chromium MD3 UX contract checks for `/demo-platform/console`:
//! - `<surface-segmented-button>` roving tabindex & ArrowRight/ArrowLeft switching
//! - `<surface-menu>` shared-prefix multi-char 500ms typeahead, timeout reset, roving arrows, Escape restore
//! - Bottom-edge `<surface-menu>` viewport collision flip (`data-sm-placement="top-*"`)
//! - `<surface-dialog>` / `<surface-tooltip>` Escape layer isolation + native dialog cancel
//! - Live `data-sm-density="-2"` compact height reduction vs `"0"` + Motion toggle

use std::time::Duration;

use weave_browser_test::Page;

use crate::support::press_key;

pub async fn verify_segmented_button_roving_ux(page: &Page) {
    // Initial state: Alpha selected (`tabindex="0"`), Beta & Gamma (`tabindex="-1"`).
    page.expect(
        "segmented button initial roving tabindex",
        "document.getElementById('seg-alpha').getAttribute('tabindex') === '0' \
         && document.getElementById('seg-beta').getAttribute('tabindex') === '-1' \
         && document.getElementById('seg-gamma').getAttribute('tabindex') === '-1' \
         && document.getElementById('seg-alpha').getAttribute('aria-checked') === 'true'",
    )
    .await;

    page.eval("document.getElementById('seg-alpha').focus()")
        .await;
    press_key(page, "ArrowRight").await;
    page.wait_for(
        "ArrowRight switches selection and roving tabindex to Beta",
        "document.activeElement?.id === 'seg-beta' \
         && document.getElementById('seg-beta').getAttribute('tabindex') === '0' \
         && document.getElementById('seg-beta').getAttribute('aria-checked') === 'true' \
         && document.getElementById('seg-alpha').getAttribute('tabindex') === '-1' \
         && document.getElementById('seg-alpha').getAttribute('aria-checked') === 'false'",
    )
    .await;

    press_key(page, "ArrowLeft").await;
    page.wait_for(
        "ArrowLeft restores selection and roving tabindex to Alpha",
        "document.activeElement?.id === 'seg-alpha' \
         && document.getElementById('seg-alpha').getAttribute('tabindex') === '0' \
         && document.getElementById('seg-beta').getAttribute('tabindex') === '-1'",
    )
    .await;
}

pub async fn verify_menu_typeahead_roving_and_escape_restore(page: &Page) {
    page.click("#console-menu-trigger").await;
    page.wait_for(
        "menu opens with viewport placement attributes and focused first item",
        "!document.getElementById('console-menu-list').hidden \
         && document.getElementById('console-menu-trigger').getAttribute('aria-expanded') === 'true' \
         && document.getElementById('console-menu').hasAttribute('data-sm-placement') \
         && document.getElementById('console-menu').hasAttribute('data-sm-align') \
         && document.activeElement?.textContent.includes('Open feedback')",
    )
    .await;

    // Roving ArrowDown -> Inspect logs; ArrowUp -> Open feedback.
    press_key(page, "ArrowDown").await;
    page.wait_for(
        "ArrowDown moves focus to Inspect logs with roving tabindex",
        "document.activeElement?.textContent.includes('Inspect logs') \
         && document.activeElement?.getAttribute('tabindex') === '0'",
    )
    .await;
    press_key(page, "ArrowUp").await;
    page.wait_for(
        "ArrowUp moves focus back to Open feedback",
        "document.activeElement?.textContent.includes('Open feedback')",
    )
    .await;

    // Multi-character shared-prefix typeahead: "r" -> "Reload config", "e" stays
    // on "Reload config", "s" ("res") jumps to "Restart pods".
    press_key(page, "r").await;
    page.wait_for(
        "typeahead 'r' lands on Reload config",
        "document.activeElement?.textContent.includes('Reload config')",
    )
    .await;
    press_key(page, "e").await;
    press_key(page, "s").await;
    page.wait_for(
        "multi-char typeahead 'res' jumps past Reload config to Restart pods",
        "document.activeElement?.textContent.includes('Restart pods') \
         && document.activeElement?.getAttribute('tabindex') === '0'",
    )
    .await;

    // After >500ms inactivity the buffer resets so 'p' jumps to "Promote canary".
    tokio::time::sleep(Duration::from_millis(600)).await;
    press_key(page, "p").await;
    page.wait_for(
        "after >500ms timeout buffer resets and 'p' focuses Promote canary",
        "document.activeElement?.textContent.includes('Promote canary')",
    )
    .await;

    // Trusted CDP Escape closes menu and restores focus back to #console-menu-trigger.
    press_key(page, "Escape").await;
    page.wait_for(
        "Escape closes menu and restores focus to trigger",
        "document.getElementById('console-menu-list').hidden \
         && document.getElementById('console-menu-trigger').getAttribute('aria-expanded') === 'false' \
         && document.activeElement?.id === 'console-menu-trigger'",
    )
    .await;
}

pub async fn verify_edge_anchored_menu_viewport_flip(page: &Page) {
    // Scroll to the bottom edge so #edge-menu-trigger sits near viewport bottom.
    page.eval("window.scrollTo(0, document.documentElement.scrollHeight)")
        .await;
    page.click("#edge-menu-trigger").await;
    page.wait_for(
        "bottom-edge menu flips above trigger with data-sm-placement='top-*'",
        "!document.getElementById('edge-menu-list').hidden \
         && (document.getElementById('edge-menu').getAttribute('data-sm-placement') || '').startsWith('top-') \
         && document.getElementById('edge-menu-list').getBoundingClientRect().bottom \
            <= document.getElementById('edge-menu-trigger').getBoundingClientRect().top + 2",
    )
    .await;

    press_key(page, "Escape").await;
    page.wait_for(
        "Escape closes flipped edge menu and restores focus",
        "document.getElementById('edge-menu-list').hidden \
         && document.activeElement?.id === 'edge-menu-trigger'",
    )
    .await;
}

pub async fn verify_dialog_tooltip_escape_layer_isolation(page: &Page) {
    page.click("#open-deploy-dialog").await;
    page.wait_for(
        "dialog opens",
        "document.getElementById('console-dialog').hasAttribute('open')",
    )
    .await;

    // Move keyboard focus with a trusted Tab onto the inner tooltip trigger
    // so `:focus-visible` opens the inner <surface-tooltip>. It starts at the
    // dialog: a Tab past the last button leaves the page in Firefox.
    page.eval("document.getElementById('console-dialog').focus()")
        .await;
    for _ in 0..4 {
        press_key(page, "Tab").await;
        if page
            .eval("document.activeElement?.id === 'dialog-tip-trigger'")
            .await
            == true
        {
            break;
        }
    }
    page.wait_for(
        "inner tooltip opens inside dialog via keyboard focus",
        "document.activeElement?.id === 'dialog-tip-trigger' \
         && !document.getElementById('dialog-inner-tip-tip').hidden \
         && document.querySelector('#console-dialog .sm-tooltip--open') !== null",
    )
    .await;

    // First Escape closes ONLY the tooltip; dialog remains open!
    press_key(page, "Escape").await;
    page.wait_for(
        "first Escape closes inner tooltip while keeping dialog open",
        "document.getElementById('dialog-inner-tip-tip').hidden \
         && document.querySelector('#console-dialog .sm-tooltip--open') === null \
         && document.getElementById('console-dialog').hasAttribute('open')",
    )
    .await;

    // Second Escape closes the dialog and restores focus back to #open-deploy-dialog.
    press_key(page, "Escape").await;
    page.wait_for(
        "second Escape closes dialog and restores focus to opener",
        "!document.getElementById('console-dialog').hasAttribute('open') \
         && document.activeElement?.id === 'open-deploy-dialog'",
    )
    .await;
}

pub async fn verify_live_density_and_motion_controls(page: &Page) {
    page.wait_for(
        "ThemeControls island hydrated",
        "document.getElementById('theme-controls-root')?.getAttribute('data-hydrated') === 'true' \
         && document.documentElement.getAttribute('data-sm-density') === '0' \
         && document.documentElement.getAttribute('data-sm-motion') === 'expressive'",
    )
    .await;

    let standard_height = page
        .eval("document.getElementById('density-probe-btn').getBoundingClientRect().height")
        .await
        .as_f64()
        .expect("numeric standard height");

    page.click("#density--2").await;
    page.wait_for(
        "density switches to -2 compact",
        "document.documentElement.getAttribute('data-sm-density') === '-2' \
         && document.getElementById('active-density-value')?.textContent.trim() === '-2'",
    )
    .await;

    let compact_height = page
        .eval("document.getElementById('density-probe-btn').getBoundingClientRect().height")
        .await
        .as_f64()
        .expect("numeric compact height");
    page.ensure(
        compact_height < standard_height && (standard_height - compact_height) >= 6.0,
        &format!(
            "expected compact density height ({compact_height}) < standard height ({standard_height})"
        ),
    )
    .await;

    page.click("#motion-standard").await;
    page.wait_for(
        "motion switches to standard",
        "document.documentElement.getAttribute('data-sm-motion') === 'standard' \
         && document.getElementById('active-motion-value')?.textContent.trim() === 'standard'",
    )
    .await;

    page.click("#density-0").await;
    page.wait_for(
        "density resets to 0",
        "document.documentElement.getAttribute('data-sm-density') === '0'",
    )
    .await;
}
