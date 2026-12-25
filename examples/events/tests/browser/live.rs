//! Signals in Surface components (ADR 0032), under the strictest policy.

use axum::http::StatusCode;
use axum::routing::get;
use events::islands::direct::{Direct, DirectProps, DirectTabs, DirectTabsProps};
use events::islands::live::{FIRST_SECRET, Live, LiveProps};
use weave::{Csp, Security, View, view};
use weave_browser_test::{Page, TestServer};
use weave_surface::{
    SurfaceScripts, SurfaceScriptsProps, SurfaceStyles, SurfaceStylesProps, assets_router,
};

use super::{clean, island_ready, pkg_dir, text};

/// Keeps the elements that the server wrote, before a script of the page runs,
/// and then does what the user did before the island started.
const FIRST: &str = "
    document.addEventListener('readystatechange', () => {
        if (document.readyState !== 'interactive') return;
        window.first = {};
        for (const e of document.querySelectorAll('[id]')) window.first[e.id] = e;
        window.early?.();
    });
    window.at = (id) => document.getElementById(id);
    window.same = (...ids) => ids.every((id) => window.first[id] && window.first[id] === at(id));
";

fn document(asking: bool, odd: bool) -> View {
    view! {
        <html lang="en"><head><meta charset="utf-8"/><title>"Live"</title>
            <SurfaceStyles base_path=""/>
            <SurfaceScripts base_path=""/>
        </head><body><main><Live asking=asking odd_values=odd/></main></body></html>
    }
}

fn direct(island: View) -> View {
    view! {
        <html lang="en"><head><meta charset="utf-8"/><title>"Direct"</title>
            <SurfaceStyles base_path=""/>
            <SurfaceScripts base_path=""/>
        </head><body><main>{island}</main></body></html>
    }
}

async fn open_direct(path: &str, ready: &str) -> (TestServer, Page) {
    let app = events::app()
        .package_dir(pkg_dir())
        .security(Security::new().csp(Csp::new().strict_style_attributes()))
        .route("/live-direct", |_| async { direct(view! { <Direct/> }) })
        .route("/live-direct-tabs", |_| async {
            direct(view! { <DirectTabs/> })
        })
        .merge(assets_router());
    let icon = get(|| async { StatusCode::NO_CONTENT });
    let server = TestServer::start(app.into_router().route("/favicon.ico", icon)).await;
    let page = Page::open().await;
    page.goto(&server.url(path)).await;
    island_ready(&page, ready).await;
    page.wait_for(
        "the script of Surface",
        "customElements.get('surface-tabs')",
    )
    .await;
    (server, page)
}

/// Opens the page. `early` runs before the scripts of the page.
async fn start(early: &str) -> (TestServer, Page) {
    open("/live", early).await
}

async fn open(path: &str, early: &str) -> (TestServer, Page) {
    let app = events::app()
        .package_dir(pkg_dir())
        .security(Security::new().csp(Csp::new().strict_style_attributes()))
        .route("/live", |_| async { document(false, false) })
        .route("/live-asking", |_| async { document(true, false) })
        .route("/live-odd", |_| async { document(false, true) })
        .merge(assets_router());
    let icon = get(|| async { StatusCode::NO_CONTENT });
    let server = TestServer::start(app.into_router().route("/favicon.ico", icon)).await;
    let page = Page::open().await;
    page.run_before_load(&format!("{FIRST} window.early = () => {{ {early} }};"))
        .await;
    page.goto(&server.url(path)).await;
    island_ready(&page, "live").await;
    page.wait_for(
        "the script of Surface",
        "customElements.get('surface-text-field') && customElements.get('surface-tabs')",
    )
    .await;
    (server, page)
}

/// Clicks a button from a script: the focus stays.
async fn run(page: &Page, id: &str) {
    page.eval(&format!("at({}).click()", text(id))).await;
}

async fn heard(page: &Page, lines: &str) {
    page.wait_for(
        "what the island heard",
        &format!("at('heard').textContent === {}", text(lines)),
    )
    .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_island_takes_the_elements_of_the_server() {
    let (_server, page) = start("").await;
    page.expect(
        "each element of the server",
        "same('name', 'name-support', 'name-count', 'secret', 'save', 'next', 'agree', 's', 'l', \
         'views', 'views-tab-one', 'filter', 'progress', 'question')",
    )
    .await;
    page.expect(
        "no event from a value that nobody changed",
        "at('heard').textContent === ''",
    )
    .await;
    page.expect("the first value", "at('name').value === 'first'")
        .await;
    clean(&page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn an_error_comes_and_goes_and_the_focus_stays() {
    let (_server, page) = start("").await;
    page.click("#name").await;
    page.eval("at('name').setSelectionRange(2, 3)").await;
    let in_place = "same('name', 'name-support') && document.activeElement === at('name') \
        && at('name').selectionStart === 2 && at('name').selectionEnd === 3";

    run(&page, "fail").await;
    page.wait_for(
        "the error",
        "at('name').getAttribute('aria-invalid') === 'true' && !at('name-support').hidden \
         && at('name-support').textContent === '<b>&\"\\'' \
         && at('name').closest('.sm-text-field--error')",
    )
    .await;
    page.expect("the same field with the focus", in_place).await;

    run(&page, "mend").await;
    page.wait_for(
        "no error",
        "at('name').getAttribute('aria-invalid') !== 'true' && at('name-support').hidden \
         && at('name-support').textContent === '' \
         && !at('name').closest('.sm-text-field--error')",
    )
    .await;
    page.expect("the same field with the focus", in_place).await;
    clean(&page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn controls_turn_off_and_on_and_an_attribute_goes_away() {
    let (_server, page) = start("").await;
    page.click("#secret").await;
    let in_place =
        "same('name', 'save', 'next', 'agree') && document.activeElement === at('secret')";

    run(&page, "turn-off").await;
    page.wait_for(
        "all off",
        "at('name').disabled && at('save').disabled && at('agree').disabled \
         && at('name').closest('.sm-text-field--disabled') \
         && !at('next').hasAttribute('href') && at('next').getAttribute('role') === 'link' \
         && at('next').getAttribute('aria-disabled') === 'true'",
    )
    .await;
    page.expect("the same elements, and the focus", in_place)
        .await;

    run(&page, "turn-on").await;
    page.wait_for(
        "all on",
        "!at('name').disabled && !at('save').disabled && !at('agree').disabled \
         && !at('name').closest('.sm-text-field--disabled') \
         && at('next').getAttribute('href') === '/next' && !at('next').hasAttribute('role')",
    )
    .await;
    page.expect("the same elements, and the focus", in_place)
        .await;
    page.click("#save").await;
    heard(&page, "save;").await;
    clean(&page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_value_reaches_a_field_that_the_user_edited() {
    let (_server, page) = start("").await;
    page.type_into("#name", "typed").await;
    heard(&page, "input typed;").await;
    page.expect("the typed text", "at('name').value === 'typed'")
        .await;

    // A copy of what the user types does not move the cursor.
    page.eval("at('name').setSelectionRange(1, 1)").await;
    page.insert_text("X").await;
    heard(&page, "input typed;input tXyped;").await;
    page.expect(
        "the cursor after the letter",
        "at('name').value === 'tXyped' && at('name').selectionStart === 2",
    )
    .await;

    run(&page, "set-name").await;
    page.wait_for("the value of the signal", "at('name').value === 'host'")
        .await;
    run(&page, "set-long").await;
    page.wait_for(
        "the counter, which the script of Surface writes",
        "at('name').value === 'eleven char' && at('name-count').textContent.trim() === '11/10'",
    )
    .await;
    page.expect(
        "the same field with the focus, and no event from the signal",
        "same('name') && document.activeElement === at('name') \
         && at('heard').textContent === 'input typed;input tXyped;'",
    )
    .await;
    clean(&page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_checkbox_and_radios_follow_after_the_user_clicked() {
    let (_server, page) = start("").await;
    page.click("#agree").await;
    heard(&page, "agree true;").await;
    run(&page, "uncheck").await;
    page.wait_for("off", "!at('agree').checked").await;
    run(&page, "check").await;
    page.wait_for("on", "at('agree').checked").await;
    page.expect(
        "the same box with the focus",
        "same('agree') && document.activeElement === at('agree')",
    )
    .await;

    page.click("#m").await;
    heard(&page, "agree true;size m;").await;
    run(&page, "large").await;
    page.wait_for(
        "the third",
        "at('l').checked && !at('m').checked && !at('s').checked",
    )
    .await;
    page.expect("the same radios", "same('s', 'm', 'l')").await;
    clean(&page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_dialog_opens_and_closes_from_both_sides() {
    let (_server, page) = start("").await;
    page.click("#name").await;
    run(&page, "ask").await;
    page.wait_for("a modal dialog", "at('question').matches(':modal')")
        .await;
    page.press("Escape").await;
    heard(&page, "close;").await;
    page.expect(
        "closed, and the focus back",
        "!at('question').open && document.activeElement === at('name')",
    )
    .await;

    // The island wrote `false` for the close of the user, so it opens again.
    run(&page, "ask").await;
    page.wait_for("open again", "at('question').matches(':modal')")
        .await;
    run(&page, "drop").await;
    heard(&page, "close;close;").await;
    page.expect(
        "the same dialog, closed, and the focus back",
        "!at('question').open && same('question', 'name') && document.activeElement === at('name')",
    )
    .await;
    clean(&page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn tabs_a_chip_and_a_progress_follow() {
    let (_server, page) = start("").await;
    let on = |tab: &str, other: &str| {
        format!(
            "at('views-tab-{tab}').getAttribute('aria-selected') === 'true' \
             && at('views-tab-{other}').getAttribute('aria-selected') === 'false' \
             && at('views-tab-{tab}').classList.contains('sm-tabs__tab--active') \
             && !at('views-panel-{tab}').hidden && at('views-panel-{other}').hidden"
        )
    };
    run(&page, "second").await;
    page.wait_for("the second tab", &on("two", "one")).await;
    page.click("#views-tab-one").await;
    heard(&page, "tab 0;").await;
    page.expect("the first tab", &on("one", "two")).await;
    // The signal knows the click of the user, so the same write works again.
    run(&page, "second").await;
    page.wait_for("the second tab again", &on("two", "one"))
        .await;

    run(&page, "select").await;
    page.wait_for(
        "the chip",
        "at('filter').getAttribute('aria-pressed') === 'true' \
         && at('filter').closest('.sm-chip--selected')",
    )
    .await;
    run(&page, "work").await;
    page.wait_for(
        "half",
        "at('progress').getAttribute('aria-valuenow') === '50' \
         && at('progress').querySelector('progress').value === 50 \
         && at('progress').querySelector('progress').textContent === '50%'",
    )
    .await;
    page.expect(
        "the same elements",
        "same('views-tab-two', 'filter', 'progress')",
    )
    .await;
    clean(&page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn what_the_user_did_before_the_start_stays() {
    let (_server, page) = start(
        "at('name').value = 'early'; at('secret').value = 'typed'; \
         at('agree').checked = true; at('m').checked = true;",
    )
    .await;
    // The field has no focus, so its `change` is over too.
    heard(&page, "input early;change;agree true;size m;").await;
    page.expect(
        "the values of the user, in the elements of the server",
        "at('name').value === 'early' && at('secret').value === 'typed' && at('agree').checked \
         && at('m').checked && !at('s').checked && same('name', 'secret', 'agree', 'm')",
    )
    .await;
    page.wait_for("the password", "at('secret-length').textContent === '5'")
        .await;
    // From here the signals lead again.
    run(&page, "set-name").await;
    run(&page, "uncheck").await;
    run(&page, "large").await;
    page.wait_for(
        "the values of the signals",
        "at('name').value === 'host' && !at('agree').checked && at('l').checked",
    )
    .await;
    clean(&page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_field_with_the_focus_gets_its_change_from_the_browser() {
    let (_server, page) = start("at('name').focus(); at('name').value = 'early';").await;
    heard(&page, "input early;").await;
    page.expect(
        "the focus stays",
        "document.activeElement === at('name') && at('name').value === 'early'",
    )
    .await;
    clean(&page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_password_is_only_a_property() {
    let (_server, page) = start("").await;
    page.wait_for(
        "the value of the signal",
        &format!("at('secret').value === {}", text(FIRST_SECRET)),
    )
    .await;
    run(&page, "set-secret").await;
    page.wait_for("the new value", "at('secret').value === 'other'")
        .await;
    page.expect(
        "no password in the page",
        &format!(
            "at('secret').getAttribute('value') === '' \
             && !document.documentElement.outerHTML.includes({})",
            text(FIRST_SECRET)
        ),
    )
    .await;
    let html = page
        .eval("fetch('/live').then((answer) => answer.text())")
        .await;
    let html = html.as_str().expect("the HTML of the server");
    assert!(html.contains("id=\"secret\"") && !html.contains(FIRST_SECRET));
    clean(&page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_component_that_the_browser_builds_follows_too() {
    let (_server, page) = start("").await;
    run(&page, "fail").await;
    run(&page, "set-name").await;
    run(&page, "more").await;
    page.wait_for(
        "the first values",
        "at('late')?.value === 'host' && at('late').getAttribute('aria-invalid') === 'true' \
         && !at('late-support').hidden",
    )
    .await;
    page.eval("window.late = at('late')").await;
    page.type_into("#late", "both").await;
    page.wait_for("the other field", "at('name').value === 'both'")
        .await;
    run(&page, "mend").await;
    run(&page, "turn-off").await;
    page.wait_for(
        "the later values, in the same element",
        "at('late') === window.late && at('late-support').hidden && at('late').disabled",
    )
    .await;
    // Its effects end with the branch.
    run(&page, "more").await;
    page.wait_for("gone", "!at('late')").await;
    run(&page, "set-long").await;
    page.wait_for("the field that stays", "at('name').value === 'eleven char'")
        .await;
    page.expect("the old field is dead", "window.late.value === 'both'")
        .await;
    clean(&page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_value_that_the_browser_changes_is_not_the_work_of_the_user() {
    let (_server, page) = open("/live-odd", "").await;
    run(&page, "late-area").await;
    page.wait_for(
        "the textarea of the browser",
        "at('late-bio')?.value === 'a\\nb'",
    )
    .await;
    page.expect(
        "no event, and the signals keep their values",
        "at('heard').textContent === '' && at('amount-signal').textContent === '1,5' \
         && at('mail-signal').textContent === ' a@b.com '",
    )
    .await;
    // Chrome says that it cannot read the number that the server wrote.
    clean(&page, &["cannot be parsed"]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_textarea_keeps_what_was_typed_before_the_start() {
    let (_server, page) = start("at('bio').value = 'early';").await;
    heard(&page, "bio early;bio change;").await;
    page.expect(
        "the typed text",
        "at('bio').value === 'early' && same('bio')",
    )
    .await;
    clean(&page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_box_that_was_clicked_before_the_start_sends_input_too() {
    let (_server, page) = start(
        "window.inputs = 0; at('agree').addEventListener('input', () => window.inputs++); \
         at('agree').checked = true;",
    )
    .await;
    heard(&page, "agree true;").await;
    page.expect("one input event", "window.inputs === 1").await;
    clean(&page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_tab_of_inner_tabs_is_not_a_tab_of_the_outer_tabs() {
    let (_server, page) = start("").await;
    page.click("#inner-tab-b").await;
    page.wait_for("the inner tab", "!at('inner-panel-b').hidden")
        .await;
    page.expect(
        "the outer tabs stay",
        "at('heard').textContent === '' && !at('outer-panel-x').hidden \
         && at('outer-tab-x').getAttribute('aria-selected') === 'true'",
    )
    .await;
    page.click("#outer-tab-y").await;
    heard(&page, "outer 1;").await;
    clean(&page, &[]).await;
}

/// The signal wins over a tab or a close from before the start (ADR 0032).
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_tab_and_a_close_from_before_the_start_get_the_state_of_the_signal() {
    let (_server, page) = open(
        "/live-asking",
        "at('views-tab-one').setAttribute('aria-selected', 'false'); \
         at('views-tab-two').setAttribute('aria-selected', 'true'); \
         at('question').removeAttribute('open');",
    )
    .await;
    page.wait_for(
        "the state of the signals",
        "at('views-tab-one').getAttribute('aria-selected') === 'true' \
         && !at('views-panel-one').hidden && at('question').open",
    )
    .await;
    page.expect("no event", "at('heard').textContent === ''")
        .await;
    clean(&page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_switch_a_select_and_a_supporting_text_follow() {
    let (_server, page) = start("").await;
    run(&page, "check").await;
    page.wait_for("the switch", "at('wifi').checked").await;
    run(&page, "break").await;
    page.wait_for(
        "the error of the select",
        "at('choice').getAttribute('aria-invalid') === 'true' \
         && at('choice-support').textContent === 'Choose one' && !at('choice-support').hidden",
    )
    .await;
    run(&page, "fail").await;
    page.wait_for(
        "the supporting text",
        "at('bio-support').textContent === '<b>&\"\\'' && !at('bio-support').hidden",
    )
    .await;
    page.expect("the same elements", "same('wifi', 'choice', 'bio')")
        .await;
    clean(&page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn sheets_and_a_drawer_open_and_close() {
    let (_server, page) = start("").await;
    let shown = "at('below').open && at('aside').open \
                 && at('drawer').classList.contains('sm-drawer--open')";
    run(&page, "panels").await;
    page.wait_for("all open", shown).await;
    run(&page, "no-panels").await;
    page.wait_for(
        "all closed",
        "!at('below').open && !at('aside').open \
         && !at('drawer').classList.contains('sm-drawer--open')",
    )
    .await;
    page.expect("the same elements", "same('below', 'aside', 'drawer')")
        .await;
    clean(&page, &[]).await;
}

/// Only `live` and `live_tabs` bring the binding into the bundle of a page.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_live_value_that_was_made_without_live_keeps_its_first_value() {
    let (_server, page) = open_direct("/live-direct", "direct").await;
    page.click("#turn-off").await;
    page.wait_for(
        "the signal",
        "document.getElementById('off').textContent === 'true'",
    )
    .await;
    page.expect(
        "no part of a component follows",
        "!document.getElementById('save').disabled \
         && document.getElementById('progress').getAttribute('aria-valuenow') === '25' \
         && document.querySelector('#progress progress').textContent === '25%' \
         && document.getElementById('name-support').hidden \
         && document.getElementById('name-support').textContent === ''",
    )
    .await;
    clean(&page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn live_tabs_follow_a_value_that_was_made_without_live() {
    let (_server, page) = open_direct("/live-direct-tabs", "direct-tabs").await;
    page.click("#second").await;
    page.wait_for(
        "the second tab",
        "document.getElementById('views-tab-two').getAttribute('aria-selected') === 'true' \
         && !document.getElementById('views-panel-two').hidden",
    )
    .await;
    clean(&page, &[]).await;
}
