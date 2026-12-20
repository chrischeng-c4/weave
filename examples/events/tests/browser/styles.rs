//! Component styles in a headless Chromium, under a strict policy (ADR 0023).

use std::sync::Arc;

use events::islands::styled::{Styled, StyledProps};
use tokio::sync::Notify;
use weave::{App, Csp, PageRequest, PageResult, Security, Suspense, SuspenseProps, View, view};
use weave_browser_test::{Page, TestServer};

use super::{clean, open, pkg_dir};

weave::styles!(shell, "css/shell.css");
weave::styles!(part, "css/part.css");
weave::styles!(answer, "css/answer.css");
weave::styles!(slow, "css/slow.css");

/// Records each removed node and the colour of `#<id>` at each swap.
const WATCH: &str = "window.removed=0;\
     new MutationObserver(all=>all.forEach(one=>window.removed+=one.removedNodes.length))\
     .observe(document,{childList:true,subtree:true});";

fn document(body: View) -> View {
    view! {
        <html><head><meta charset="utf-8"/><title>"Styles"</title></head><body>
            <main>{body}</main>
        </body></html>
    }
}

fn app() -> App {
    events::app()
        .package_dir(pkg_dir())
        .security(Security::new().csp(Csp::new().strict_style_attributes()))
}

/// The condition: the text of `#<id>` has this red, green and blue.
fn colour(id: &str, red: u8, green: u8, blue: u8) -> String {
    format!(
        "document.getElementById('{id}') && getComputedStyle(document.getElementById('{id}')).color === 'rgb({red}, {green}, {blue})'"
    )
}

/// A page script for a browser without constructable style sheets.
const WITHOUT_SHEETS: &str = "delete window.CSSStyleSheet;";

fn without_sheets(bare: bool) -> Option<View> {
    bare.then(|| view! { <script>{WITHOUT_SHEETS}</script> })
}

/// The condition: no id is recorded, since no sheet was added.
const NO_ID: &str = "Object.keys(window.__weaveCss || {}).length === 0";

/// Records the colour of `#<id>` when its region is swapped in.
async fn at_swap(page: &Page, id: &str) {
    page.eval(&format!(
        "document.addEventListener('weave:after-swap',()=>{{\
         const found=document.getElementById('{id}');\
         if(found&&!window.seen)window.seen=getComputedStyle(found).color}})"
    ))
    .await;
}

async fn seen(page: &Page, colour: &str) {
    page.wait_for(
        "the colour at the swap",
        &format!("window.seen === '{colour}'"),
    )
    .await;
}

fn sheets(count: usize) -> String {
    format!("document.adoptedStyleSheets.length === {count}")
}

/// A page with a part that waits for `gate`.
fn streamed(gate: Arc<Notify>, bare: bool) -> App {
    app().route("/styles", move |_: PageRequest| {
        let gate = Arc::clone(&gate);
        let content = async move {
            gate.notified().await;
            view! {
                <p id="late" class=part::part>"late"</p>
                <p id="quote" class=part::quote></p>
                <p id="again" class=shell::shell>"again"</p>
            }
        };
        async move {
            document(view! {
                {without_sheets(bare)}
                <p id="first" class=shell::shell>"first"</p>
                <Suspense fallback="Loading" content={content}/>
            })
        }
    })
}

/// Opens `/styles` without waiting for the end of the stream.
async fn begin(app: App) -> (TestServer, Page) {
    let server = TestServer::start(app.into_router()).await;
    let page = Page::open().await;
    let url = server.url("/styles");
    page.eval(&format!("location.href = '{url}'")).await;
    page.wait_for("the first part", "document.getElementById('first')")
        .await;
    (server, page)
}

#[tokio::test]
#[ignore = "needs Chromium"]
async fn the_first_part_and_a_late_part_have_their_styles() {
    let gate = Arc::new(Notify::new());
    let (_server, page) = begin(streamed(Arc::clone(&gate), false)).await;
    page.wait_for("the first style", &colour("first", 10, 0, 0))
        .await;
    at_swap(&page, "late").await;
    gate.notify_one();
    seen(&page, "rgb(20, 0, 0)").await;
    page.wait_for("the late style", &colour("late", 20, 0, 0))
        .await;
    page.wait_for("the style of the first part", &colour("again", 10, 0, 0))
        .await;
    page.wait_for(
        "the text of the CSS",
        "getComputedStyle(document.getElementById('quote'),'::after').content.includes('<&>')",
    )
    .await;
    // Only the file that the page did not have.
    page.expect("one adopted sheet", &sheets(1)).await;
    clean(&page, &["favicon"]).await;
}

/// A page with a form whose answer has a class that the page does not.
fn form(streams: bool, bare: bool) -> App {
    app()
        .route("/styles", move |_: PageRequest| async move {
            document(view! {
                {without_sheets(bare)}
                <p id="first" class=shell::shell>"first"</p>
                <form method="post"><button id="send">"Send"</button></form>
            })
        })
        .action("/styles", move |_: PageRequest| async move {
            let slow = async {
                tokio::task::yield_now().await;
                view! { <p id="slow" class=slow::slow>"slow"</p> }
            };
            let more = streams.then(|| view! { <Suspense fallback="…" content={slow}/> });
            PageResult::from(document(view! {
                <p id="answer" class=answer::answer>"answer"</p>
                <p id="again" class=shell::shell>"again"</p>
                {more}
            }))
        })
}

#[tokio::test]
#[ignore = "needs Chromium"]
async fn the_answer_to_an_enhanced_form_has_its_styles() {
    let (_server, page) = open(form(false, false).into_router(), "/styles").await;
    page.wait_for("the first style", &colour("first", 10, 0, 0))
        .await;
    at_swap(&page, "answer").await;
    page.mark_window().await;
    page.click("#send").await;
    seen(&page, "rgb(30, 0, 0)").await;
    page.wait_for("the style of the page", &colour("again", 10, 0, 0))
        .await;
    page.ensure(page.window_is_marked().await, "no new page load")
        .await;
    page.expect("one adopted sheet", &sheets(1)).await;
    clean(&page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium"]
async fn a_streamed_answer_to_an_enhanced_form_has_its_styles() {
    let (_server, page) = open(form(true, false).into_router(), "/styles").await;
    at_swap(&page, "slow").await;
    page.click("#send").await;
    seen(&page, "rgb(40, 0, 0)").await;
    page.wait_for("the other style", &colour("answer", 30, 0, 0))
        .await;
    page.expect("two adopted sheets", &sheets(2)).await;
    clean(&page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium"]
async fn an_island_brings_the_files_of_classes_that_appear_later() {
    let app = app().route("/styles", |_: PageRequest| async {
        document(view! { <script>{WATCH}</script><Styled/> })
    });
    let (_server, page) = open(app.into_router(), "/styles").await;
    page.wait_for("the first style", &colour("state", 2, 2, 2))
        .await;
    // The island is hydrated when a click works.
    page.wait_for(
        "the island",
        "performance.getEntriesByType('resource').some(e => e.name.endsWith('.wasm'))",
    )
    .await;
    // The package records the id of a `<style>` of the page.
    page.wait_for(
        "the id of the style of the page",
        "window.__weaveCss && window.__weaveCss[document.querySelector('style[data-weave-css]').dataset.weaveCss]",
    )
    .await;
    page.expect("nothing adopted at the start", &sheets(0))
        .await;
    for _ in 0..50 {
        page.click("#toggle").await;
        if page.eval(&colour("state", 3, 3, 3)).await == true {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    page.wait_for("the later style", &colour("state", 3, 3, 3))
        .await;
    page.wait_for("the style of the new element", &colour("shown", 4, 4, 4))
        .await;
    // One file for the closure and one for the branch.
    page.expect("two adopted sheets", &sheets(2)).await;
    clean(&page, &["favicon"]).await;
}

#[tokio::test]
#[ignore = "needs Chromium"]
async fn hydration_of_a_styled_island_changes_no_node() {
    let app = app().route("/styles", |_: PageRequest| async {
        document(view! { <script>{WATCH}</script><Styled/> })
    });
    let (_server, page) = open(app.into_router(), "/styles").await;
    page.wait_for(
        "the island",
        "performance.getEntriesByType('resource').some(e => e.name.endsWith('.wasm'))",
    )
    .await;
    // The click shows that the island runs.
    for _ in 0..50 {
        page.eval("window.before = window.removed").await;
        page.click("#toggle").await;
        if page.eval("!!document.getElementById('shown')").await == true {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    page.expect("no node was removed by hydration", "window.before === 0")
        .await;
    clean(&page, &["favicon"]).await;
}

#[tokio::test]
#[ignore = "needs Chromium"]
async fn a_late_part_arrives_also_without_constructable_sheets() {
    let gate = Arc::new(Notify::new());
    let (_server, page) = begin(streamed(Arc::clone(&gate), true)).await;
    gate.notify_one();
    page.wait_for(
        "the content in its place",
        "document.getElementById('late') && !document.querySelector('weave-part') \
         && !document.querySelector('main').textContent.includes('Loading')",
    )
    .await;
    page.wait_for("the style of the first part", &colour("first", 10, 0, 0))
        .await;
    page.expect("no style of the late file", &colour("late", 0, 0, 0))
        .await;
    page.expect("no id", NO_ID).await;
    clean(&page, &["favicon"]).await;
}

#[tokio::test]
#[ignore = "needs Chromium"]
async fn a_form_answer_arrives_also_without_constructable_sheets() {
    let (_server, page) = open(form(true, true).into_router(), "/styles").await;
    page.mark_window().await;
    page.click("#send").await;
    page.wait_for(
        "the answer and its part",
        "document.getElementById('answer') && document.getElementById('slow')",
    )
    .await;
    page.ensure(page.window_is_marked().await, "no new page load")
        .await;
    page.expect("no style of the answer", &colour("answer", 0, 0, 0))
        .await;
    page.expect("no id", NO_ID).await;
    clean(&page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium"]
async fn an_island_runs_also_without_constructable_sheets() {
    let app = app().route("/styles", |_: PageRequest| async {
        document(view! { {without_sheets(true)}<Styled/> })
    });
    let (_server, page) = open(app.into_router(), "/styles").await;
    for _ in 0..50 {
        page.click("#toggle").await;
        if page.eval("!!document.getElementById('shown')").await == true {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    page.expect("the new element", "!!document.getElementById('shown')")
        .await;
    page.expect(
        "no id of a later file",
        "Object.keys(window.__weaveCss || {}).length === 1",
    )
    .await;
    clean(&page, &["favicon"]).await;
}
