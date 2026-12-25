//! A list that changes in place, in a headless Chromium (ADR 0024).

use std::sync::Arc;

use axum::extract::Request;
use axum::http::StatusCode;
use axum::middleware::{self, Next};
use axum::routing::get;
use events::islands::grow::{Grow, GrowProps};
use events::islands::printed::{Printed, PrintedProps};
use events::islands::tasks::{Tasks, TasksProps};
use tokio::sync::Semaphore;
use weave::{Csp, Security, view};
use weave_browser_test::{Page, TestServer};

use crate::{clean, document, pkg_dir};

/// Serves `/tasks` and opens it. The WASM file waits for a permit of the gate.
async fn serve() -> (TestServer, Page, Arc<Semaphore>) {
    let gate = Arc::new(Semaphore::new(0));
    let held = Arc::clone(&gate);
    let router = events::app()
        .package_dir(pkg_dir())
        .security(Security::new().csp(Csp::new()))
        .route("/tasks", |_| async {
            document(view! { <Tasks/> <Grow/> <Printed/> })
        })
        .into_router()
        .route("/favicon.ico", get(|| async { StatusCode::NO_CONTENT }))
        .layer(middleware::from_fn(move |request: Request, next: Next| {
            let gate = Arc::clone(&held);
            async move {
                if request.uri().path().ends_with(".wasm") {
                    drop(gate.acquire().await);
                }
                next.run(request).await
            }
        }));
    let server = TestServer::start(router).await;
    let page = Page::open().await;
    page.goto(&server.url("/tasks")).await;
    (server, page, gate)
}

async fn hydrated(page: &Page) {
    page.wait_for(
        "the hydration",
        "document.getElementById('tasks-root')?.dataset.hydrated === 'true'",
    )
    .await;
}

async fn open() -> (TestServer, Page) {
    let (server, page, gate) = serve().await;
    gate.add_permits(1);
    hydrated(&page).await;
    (server, page)
}

/// Clicks from a script: the focus does not move.
async fn click(page: &Page, id: &str) {
    page.eval(&format!("document.getElementById('{id}').click()"))
        .await;
}

fn row(id: u32) -> String {
    format!("document.querySelector('#tasks > li[data-id=\"{id}\"]')")
}

const ORDER: &str =
    "[...document.querySelectorAll('#tasks > li')].map(li => li.dataset.id).join('')";
const STATUS: &str =
    "[...document.querySelectorAll('#tasks > li .total')].map(e => e.textContent).join(',')";
const SHOWN: &str =
    "[...document.querySelectorAll('#shown > li')].map(li => li.textContent).join(',')";

/// Records each change of the DOM of `#tasks`.
const WATCH: &str = "window.__changes = []; \
    new MutationObserver(all => window.__changes.push(...all)).observe( \
        document.getElementById('tasks'), \
        { subtree: true, childList: true, attributes: true, characterData: true })";

async fn is(page: &Page, what: &str, expression: &str, value: &str) {
    page.wait_for(what, &format!("{expression} === '{value}'"))
        .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_first_update_after_hydration_changes_only_that_item() {
    let (_server, page, gate) = serve().await;
    page.eval(&format!(
        "window.__rows = [...document.querySelectorAll('#tasks > li')]; \
         window.__text = {}.querySelector('.total').firstChild",
        row(2)
    ))
    .await;
    gate.add_permits(1);
    hydrated(&page).await;
    page.eval(WATCH).await;
    click(&page, "status-2").await;
    is(&page, "the new status", STATUS, "todo,done,todo,todo,todo").await;
    page.expect(
        "the server nodes stay",
        "[...document.querySelectorAll('#tasks > li')].every((li, i) => li === window.__rows[i])",
    )
    .await;
    page.expect(
        "one change, of one text",
        "window.__changes.length === 1 && window.__changes[0].target === window.__text",
    )
    .await;
    clean(&page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn equal_content_writes_nothing_also_in_an_item_built_in_the_browser() {
    let (_server, page) = open().await;
    click(&page, "add").await;
    is(&page, "the new item", ORDER, "123456").await;
    page.eval(WATCH).await;
    click(&page, "report").await;
    click(&page, "same").await;
    click(&page, "report").await;
    page.expect(
        "the bindings ran",
        "document.getElementById('ran').textContent.includes('probe:6')",
    )
    .await;
    page.expect("no change of the DOM", "window.__changes.length === 0")
        .await;
    clean(&page, &[]).await;
}

/// The state of the focused input of task `id`.
async fn expect_typing(page: &Page, id: u32, when: &str) {
    page.expect(
        &format!("focus, cursor and text of task {id} {when}"),
        &format!(
            "document.activeElement === window.__input && window.__input.isConnected \
             && window.__input === {}.querySelector('input') && window.__blurs === 0 \
             && window.__input.value === 'half typed' \
             && window.__input.selectionStart === 2 && window.__input.selectionEnd === 6",
            row(id)
        ),
    )
    .await;
}

async fn start_typing(page: &Page, id: u32) {
    page.type_into(
        &format!("#tasks > li[data-id=\"{id}\"] input"),
        "half typed",
    )
    .await;
    page.eval(
        "window.__input = document.activeElement; window.__input.setSelectionRange(2, 6); \
         window.__blurs = 0; window.__input.onblur = () => window.__blurs++",
    )
    .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_focused_input_keeps_focus_cursor_and_text_when_the_list_changes() {
    for id in [1, 2, 4, 5] {
        let (_server, page) = open().await;
        start_typing(&page, id).await;
        click(&page, "all").await;
        is(
            &page,
            "new statuses",
            STATUS,
            "todo!,todo!,todo!,todo!,todo!",
        )
        .await;
        expect_typing(&page, id, "after its own change").await;
        click(&page, "front").await;
        is(&page, "the last item first", ORDER, "51234").await;
        expect_typing(&page, id, "after the last item moved to the front").await;
        click(&page, "reverse").await;
        is(&page, "the reversed list", ORDER, "43215").await;
        expect_typing(&page, id, "after a reverse").await;
        // Order, content, a new item and a removed one at once.
        click(&page, "mixed").await;
        is(&page, "all at once", ORDER, "59124").await;
        expect_typing(&page, id, "after all changes at once").await;
        is(
            &page,
            "their content",
            STATUS,
            "todo!?,todo?,todo!?,todo!?,todo!?",
        )
        .await;
        page.press("x").await;
        page.expect(
            "typing goes on at the cursor",
            "window.__input.value === 'haxyped'",
        )
        .await;
        clean(&page, &[]).await;
    }
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn scroll_positions_in_items_stay() {
    let (_server, page) = open().await;
    page.eval("document.querySelectorAll('.notes').forEach(e => e.scrollTop = 30)")
        .await;
    click(&page, "all").await;
    page.expect(
        "a change of content moves nothing",
        "[...document.querySelectorAll('.notes')].every(e => e.scrollTop === 30)",
    )
    .await;
    start_typing(&page, 2).await;
    click(&page, "reverse").await;
    is(&page, "the reversed list", ORDER, "54321").await;
    page.expect(
        "the focused item does not move",
        &format!("{}.querySelector('.notes').scrollTop === 30", row(2)),
    )
    .await;
    clean(&page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_removed_item_runs_no_code_again() {
    let (_server, page) = open().await;
    page.eval(&format!("window.__hit = {}.querySelector('.hit')", row(2)))
        .await;
    click(&page, "report").await;
    click(&page, "remove-2").await;
    is(&page, "the list", ORDER, "1345").await;
    page.eval("window.__hit.click()").await;
    click(&page, "report").await;
    page.expect(
        "the cleanup ran, and nothing else of the item",
        "(ran => ran.includes('gone:2') && ran.includes('probe:1') \
            && !ran.includes('probe:2') && !ran.includes('hit:2')) \
         (document.getElementById('ran').textContent.split(';'))",
    )
    .await;
    clean(&page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_removed_item_of_a_list_built_in_the_browser_runs_no_code_again() {
    let (_server, page) = open().await;
    click(&page, "fresh").await;
    page.wait_for(
        "the list",
        "document.querySelectorAll('#late > li').length === 5",
    )
    .await;
    click(&page, "report").await;
    click(&page, "remove-2").await;
    is(&page, "the list", ORDER, "1345").await;
    click(&page, "report").await;
    page.expect(
        "nothing of the removed item ran",
        "(ran => ran.includes('late:1') && !ran.includes('late:2')) \
         (document.getElementById('ran').textContent.split(';'))",
    )
    .await;
    clean(&page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn items_with_the_same_key_are_matched_in_their_order() {
    let (_server, page) = open().await;
    click(&page, "twins").await;
    is(&page, "two items with one key", ORDER, "11").await;
    page.eval("window.__twins = [...document.querySelectorAll('#tasks > li')]")
        .await;
    click(&page, "twin-done").await;
    is(&page, "only the second changes", STATUS, "todo,done").await;
    page.expect(
        "the same nodes",
        "[...document.querySelectorAll('#tasks > li')].every((li, i) => li === window.__twins[i])",
    )
    .await;
    clean(&page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_list_inside_an_item_changes_in_place() {
    let (_server, page) = open().await;
    page.eval(&format!(
        "window.__tag = {}.querySelector('.tags li')",
        row(1)
    ))
    .await;
    click(&page, "tag-1").await;
    let tags = format!(
        "[...{}.querySelectorAll('.tags li')].map(e => e.textContent).join()",
        row(1)
    );
    is(&page, "the new tag", &tags, "new,tag-1").await;
    click(&page, "reverse").await;
    is(&page, "the reversed list", ORDER, "54321").await;
    page.expect(
        "the old tag is the same node",
        &format!(
            "{}.querySelectorAll('.tags li')[1] === window.__tag",
            row(1)
        ),
    )
    .await;
    clean(&page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_show_at_the_root_of_an_item_moves_and_leaves_with_it() {
    let (_server, page) = open().await;
    let all = "task 1,task 2,task 3,task 4,task 5";
    is(&page, "the list", SHOWN, all).await;
    click(&page, "open-2").await;
    is(
        &page,
        "the branch",
        SHOWN,
        "task 1,extra,task 2,task 3,task 4,task 5",
    )
    .await;
    click(&page, "reverse").await;
    is(
        &page,
        "it moved",
        SHOWN,
        "task 5,task 4,task 3,extra,task 2,task 1",
    )
    .await;
    click(&page, "remove-2").await;
    is(&page, "it left", SHOWN, "task 5,task 4,task 3,task 1").await;
    clean(&page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_list_inside_a_hidden_show_keeps_its_items() {
    let (_server, page) = open().await;
    // An item that the list adds after the branch was built leaves with it.
    click(&page, "add").await;
    is(
        &page,
        "the list",
        SHOWN,
        "task 1,task 2,task 3,task 4,task 5,task 6",
    )
    .await;
    click(&page, "visible").await;
    is(&page, "nothing is shown", SHOWN, "").await;
    click(&page, "rename-1").await;
    click(&page, "reverse").await;
    click(&page, "visible").await;
    is(
        &page,
        "all items, as they are now",
        SHOWN,
        "task 6,task 5,task 4,task 3,task 2,renamed",
    )
    .await;
    clean(&page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_write_to_the_list_while_it_is_built_is_shown() {
    let (_server, page) = open().await;
    is(
        &page,
        "both items",
        "[...document.querySelectorAll('#grow li')].map(e => e.textContent).join()",
        "1,2",
    )
    .await;
    clean(&page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_handler_writes_the_list_while_it_reads_its_item() {
    let (_server, page) = open().await;
    page.eval(&format!("{}.querySelector('.finish').click()", row(2)))
        .await;
    is(
        &page,
        "the new status",
        STATUS,
        "todo,finished task 2,todo,todo,todo",
    )
    .await;
    clean(&page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_composition_of_an_input_method_goes_on_while_the_list_changes() {
    let (_server, page) = open().await;
    let input = "#tasks > li[data-id=\"5\"] input";
    page.type_into(input, "ab").await;
    page.eval(
        "window.__input = document.activeElement; window.__events = []; \
         for (const name of ['compositionstart', 'compositionend', 'blur']) \
             window.__input.addEventListener(name, () => window.__events.push(name))",
    )
    .await;
    page.compose("ㄋ").await;
    page.compose("你").await;
    for change in ["all", "front", "reverse", "rename-1", "mixed"] {
        click(&page, change).await;
    }
    is(&page, "the changed list", ORDER, "59124").await;
    page.expect(
        "the composition is open",
        "document.activeElement === window.__input && window.__input.value === 'ab你' \
         && window.__events.join() === 'compositionstart'",
    )
    .await;
    page.compose("你好").await;
    page.insert_text("你好").await;
    page.expect(
        "it ends with the committed text",
        "window.__input.value === 'ab你好' \
         && window.__events.join() === 'compositionstart,compositionend'",
    )
    .await;
    clean(&page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn one_item_of_a_long_list_changes() {
    let (_server, page) = open().await;
    click(&page, "thousand").await;
    page.wait_for(
        "the long list",
        "document.querySelectorAll('#tasks > li').length === 1000",
    )
    .await;
    // The update is done when the click returns.
    let time = page
        .eval(
            "(() => { const button = document.getElementById('status-2'); \
               const start = performance.now(); button.click(); \
               return performance.now() - start; })()",
        )
        .await;
    println!("one changed item of 1,000, debug build: {time} ms");
    page.expect(
        "the new status",
        &format!("{}.querySelector('.total').textContent === 'done'", row(2)),
    )
    .await;
    clean(&page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_list_that_the_browser_renders_as_html_keeps_no_signal() {
    let (_server, page) = open().await;
    click(&page, "print").await;
    page.expect(
        "the HTML of the list",
        "document.getElementById('printed').textContent.includes('<b>5</b>')",
    )
    .await;
    click(&page, "stale").await;
    page.expect(
        "the signal of the item has ended",
        "document.getElementById('stale-seen').textContent === ''",
    )
    .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_list_builds_no_item_more_after_its_hydration_failed() {
    let (_server, page, gate) = serve().await;
    // The island does not match after its list, which hydrated already.
    page.eval("document.getElementById('grow-end').replaceWith(document.createElement('div'))")
        .await;
    gate.add_permits(1);
    hydrated(&page).await;
    is(
        &page,
        "the list that was built again",
        "[...document.querySelectorAll('#grow li')].map(e => e.textContent).join()",
        "1,2",
    )
    .await;
    // One item of the failed hydration, then the two of the new build.
    is(
        &page,
        "the builds",
        "document.documentElement.dataset.built",
        "1;1;2;",
    )
    .await;
    clean(&page, &[]).await;
}
