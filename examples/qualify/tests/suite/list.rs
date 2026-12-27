//! `/list`: hydration, the content security policy and the focus in `<For>`.

use weave_browser_test::{Page, TestServer};

use crate::common::{self, text};
use crate::{browser, open, serve};

const ORDER: &str = "[...document.querySelectorAll('#rows > li')].map(li => li.dataset.id).join()";

const BOX: &str = "getComputedStyle(document.getElementById('box')).backgroundColor";

/// The order of the rows as it is now.
async fn order(page: &Page) -> String {
    page.eval(ORDER)
        .await
        .as_str()
        .expect("the order of the rows")
        .to_owned()
}

/// Waits until the list changed its order. It does so each 2 seconds.
async fn reordered(page: &Page) {
    let before = order(page).await;
    page.wait_for("another order", &format!("{ORDER} !== '{before}'"))
        .await;
}

async fn ready(server: &TestServer, page: &Page) {
    server.wait_for_received("/list", 1).await;
    text(page, "status", "ready").await;
}

/// Matrix: hydration. No node of the server is replaced, and a click works.
/// The WebAssembly is held until the test has the nodes of the server.
#[tokio::test]
#[ignore = "needs any browser"]
async fn hydration_keeps_every_node_and_a_click_adds_a_row() {
    let (server, page) = serve(common::app("1", None).into_router()).await;
    let wasm = "/_weave/qualify_bg.wasm";
    server.hold(wasm);
    page.goto(&server.url("/list")).await;
    server.wait_for_received(wasm, 1).await;
    page.expect(
        "the page of the server",
        "document.getElementById('status').textContent !== 'ready' \
         && document.querySelectorAll('#rows > li').length === 4",
    )
    .await;
    page.eval("(window.nodes = [...document.querySelectorAll('body *')], null)")
        .await;
    server.release();
    text(&page, "status", "ready").await;
    page.expect(
        "no node was replaced",
        "window.nodes.length > 10 && window.nodes.every(node => node.isConnected)",
    )
    .await;
    page.click("#add").await;
    page.wait_for(
        "one more row",
        "document.querySelectorAll('#rows > li').length === 5",
    )
    .await;
}

/// Matrix: policy and strict styles. The component style gives the box its
/// color under the policy, a `style` attribute has no effect, and the browser
/// reports it.
#[tokio::test]
#[ignore = "needs any browser"]
async fn the_policy_keeps_the_component_style_and_blocks_a_style_attribute() {
    let (server, page) = open("/list").await;
    ready(&server, &page).await;
    let green = format!("{BOX} === 'rgb(0, 128, 0)'");
    page.expect("a green box", &green).await;
    page.expect(
        "the style of the islands",
        "getComputedStyle(document.querySelector('weave-island')).display === 'contents'",
    )
    .await;
    page.eval(
        "(document.getElementById('box').setAttribute('style', 'background-color: blue'), null)",
    )
    .await;
    page.expect("still green", &green).await;
    server.wait_for_report().await;
    let reports = server.reports();
    for report in &reports {
        assert!(!report.report_only, "{report:?}");
        assert!(report.directive.starts_with("style-src"), "{report:?}");
        if ["chromium", "firefox"].contains(&browser().as_str()) {
            assert_eq!(report.directive, "style-src-attr", "{report:?}");
        }
    }
    println!("the report of {}: {}", browser(), reports[0].directive);
    // The component style is what makes it green: without its class, the box is
    // the red of `style.css`.
    page.eval("(document.getElementById('box').className = 'box', null)")
        .await;
    page.expect("a red box", &format!("{BOX} === 'rgb(176, 0, 32)'"))
        .await;
}

/// Matrix: focus in `<For>`. The focused field keeps its node, its text and
/// the focus while the list changes its order.
#[tokio::test]
#[ignore = "needs any browser"]
async fn the_focus_and_the_text_stay_while_the_list_changes() {
    let (server, page) = open("/list").await;
    ready(&server, &page).await;
    // In this order, the next change moves row 3 from the end to the front, so
    // it is the row that the list has to move around. Right after a change the
    // list stays for almost 2 seconds, so the click lands on the row.
    reordered(&page).await;
    page.wait_for("row 3 at the end", &format!("{ORDER} === '4,1,2,3'"))
        .await;
    page.type_into("#rows > li[data-id=\"3\"] input", "abc")
        .await;
    page.eval("(window.field = document.activeElement, null)")
        .await;
    reordered(&page).await;
    reordered(&page).await;
    page.expect(
        "the same field with its text and the focus",
        "document.activeElement === window.field && window.field.value === 'abc' \
         && window.field.closest('li').dataset.id === '3'",
    )
    .await;
}
