//! The example in a headless Chromium. The test holds the answers of the API.
//!
//! Run with:
//! `CARGO_TARGET_DIR=/tmp/cargo-target/weave cargo test -p approvals -- --include-ignored`

#[path = "../../../events/tests/common/pkg.rs"]
mod pkg;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

use axum::extract::Request;
use axum::http::{StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::IntoResponse;
use axum::routing::get;
use tokio::sync::Semaphore;
use weave_browser_test::{CLOCK, Page, TestServer};

/// The browser writes this line for each status of 400 and more.
const FAILED: &str = "Failed to load resource";

/// What the test does with the requests to one path.
#[derive(Clone)]
struct Rule {
    gate: Arc<Semaphore>,
    /// The answer in place of the one of the API.
    status: Option<StatusCode>,
}

/// Holds requests, and keeps what came: method, path and login.
#[derive(Clone, Default)]
struct Gate {
    rules: Arc<Mutex<HashMap<String, Rule>>>,
    came: Arc<Mutex<Vec<String>>>,
}

impl Gate {
    fn rule(&self, path: &str, permits: usize, status: Option<StatusCode>) -> Arc<Semaphore> {
        let gate = Arc::new(Semaphore::new(permits));
        let rule = Rule {
            gate: Arc::clone(&gate),
            status,
        };
        self.rules.lock().unwrap().insert(path.to_owned(), rule);
        gate
    }

    /// Holds the answers of `path`, until the test adds a permit.
    fn hold(&self, path: &str, status: Option<StatusCode>) -> Arc<Semaphore> {
        self.rule(path, 0, status)
    }

    fn answer(&self, path: &str, status: StatusCode) {
        self.rule(path, 1000, Some(status));
    }

    /// The logins of the requests that came for this method and path.
    fn logins(&self, request: &str) -> Vec<String> {
        let came = self.came.lock().unwrap();
        let found = came.iter().filter_map(|line| line.strip_prefix(request));
        found.map(|login| login.trim().to_owned()).collect()
    }

    async fn pass(self, request: Request, next: Next) -> axum::response::Response {
        let path = request.uri().path().to_owned();
        if path.starts_with("/api/") {
            let login = request.headers().get(header::AUTHORIZATION);
            let login = login.map_or("-", |login| login.to_str().unwrap());
            let line = format!("{} {path} {login}", request.method());
            self.came.lock().unwrap().push(line);
        }
        let rule = self.rules.lock().unwrap().get(&path).cloned();
        if let Some(rule) = rule {
            rule.gate.acquire().await.unwrap().forget();
            if let Some(status) = rule.status {
                return status.into_response();
            }
        }
        next.run(request).await
    }
}

async fn open() -> (TestServer, Page, Gate) {
    static PKG: OnceLock<PathBuf> = OnceLock::new();
    let folder = PKG.get_or_init(|| pkg::build("approvals")).clone();
    let gate = Gate::default();
    let passing = gate.clone();
    let router = approvals::server::server()
        .package_dir(folder)
        .into_router()
        .route("/favicon.ico", get(async || StatusCode::NO_CONTENT))
        .layer(middleware::from_fn(move |request, next| {
            passing.clone().pass(request, next)
        }));
    let server = TestServer::start(router).await;
    let page = Page::open().await;
    page.run_before_load(CLOCK).await;
    page.goto(&server.url("/")).await;
    page.wait_for(
        "the island",
        "document.getElementById('approvals')?.dataset.hydrated === 'true'",
    )
    .await;
    (server, page, gate)
}

/// Signs in with the button of this number, and waits for the list.
async fn enter(page: &Page, number: u32, first: &str) {
    page.click(&format!(".enter:nth-of-type({number})")).await;
    lists(page, first).await;
}

async fn lists(page: &Page, first: &str) {
    page.wait_for(
        &format!("the item {first}"),
        &format!("document.querySelector('#items .title')?.textContent === '{first}'"),
    )
    .await;
}

fn text(selector: &str) -> String {
    format!("(document.querySelector('{selector}')?.textContent ?? '')")
}

async fn text_is(page: &Page, selector: &str, expected: &str) {
    let expected = serde_json::Value::from(expected);
    page.wait_for(
        &format!("{expected} in {selector}"),
        &format!("{} === {expected}", text(selector)),
    )
    .await;
}

fn row(id: u32) -> String {
    format!("#items li[data-id=\"{id}\"]")
}

/// Waits until the server got the request `count` times.
async fn came(gate: &Gate, request: &str, count: usize) {
    for _ in 0..500 {
        if gate.logins(request).len() >= count {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert_eq!(gate.logins(request).len(), count, "{request}");
}

/// No error and no broken policy, apart from `failed` answers with an error.
async fn clean(page: &Page, failed: usize) {
    let console = page.console();
    let expected = console.iter().filter(|line| line.contains(FAILED)).count();
    page.ensure(
        expected == failed && console.len() == failed && page.violations().is_empty(),
        &format!("{failed} failed answers and nothing else in the console"),
    )
    .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_answer_of_the_first_item_never_shows_below_the_second() {
    let (_server, page, gate) = open().await;
    enter(&page, 1, "Laptop").await;
    page.eval(
        "window.__seen = []; new MutationObserver(() => \
         window.__seen.push(document.getElementById('detail')?.textContent ?? '')) \
         .observe(document.body, { subtree: true, childList: true, characterData: true })",
    )
    .await;
    let held = gate.hold("/api/items/1", None);
    page.click(&format!("{} .title", row(1))).await;
    came(&gate, "GET /api/items/1 ", 1).await;
    text_is(&page, "#detail-state", "Loading…").await;
    page.click(&format!("{} .title", row(2))).await;
    text_is(&page, "#detail h2", "Train tickets").await;
    page.wait_for_cancelled(1).await;
    held.add_permits(1);
    // A whole request after it: the first answer had its time.
    page.click(&format!("{} .title", row(3))).await;
    text_is(&page, "#detail h2", "Desk lamp").await;
    page.expect(
        "the first text never showed",
        "window.__seen.length > 0 && !window.__seen.some(text => text.includes('does not start'))",
    )
    .await;
    clean(&page, 0).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_failed_write_names_the_item_that_the_filter_hides() {
    let (_server, page, gate) = open().await;
    enter(&page, 1, "Laptop").await;
    let first = gate.hold("/api/items/1/status", Some(StatusCode::CONFLICT));
    let second = gate.hold("/api/items/2/status", None);
    page.click(&format!("{} .approve", row(1))).await;
    page.click(&format!("{} .decline", row(2))).await;
    text_is(&page, &format!("{} .status", row(1)), "sending…").await;
    text_is(&page, &format!("{} .status", row(2)), "sending…").await;
    came(&gate, "POST /api/items/1/status", 1).await;
    came(&gate, "POST /api/items/2/status", 1).await;

    page.type_into("#filter", "train").await;
    lists(&page, "Train tickets").await;
    page.expect(
        "one item",
        "document.querySelectorAll('#items li').length === 1",
    )
    .await;
    first.add_permits(1);
    page.wait_for(
        "a message with the name",
        &format!("{}.includes('\"Laptop\" was not changed')", text("#notice")),
    )
    .await;
    text_is(&page, &format!("{} .status", row(2)), "sending…").await;
    second.add_permits(1);
    text_is(&page, "#notice", "\"Train tickets\" is declined.").await;
    text_is(&page, &format!("{} .status", row(2)), "declined").await;
    clean(&page, 1).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_next_account_hears_nothing_of_the_first() {
    for sign_out in [true, false] {
        let (_server, page, gate) = open().await;
        enter(&page, 1, "Laptop").await;
        let load = gate.hold("/api/items/1", None);
        let write = gate.hold("/api/items/1/status", None);
        page.click(&format!("{} .title", row(1))).await;
        page.click(&format!("{} .approve", row(1))).await;
        came(&gate, "GET /api/items/1 ", 1).await;
        came(&gate, "POST /api/items/1/status", 1).await;

        if sign_out {
            page.click("#leave").await;
            enter(&page, 2, "Office plants").await;
        } else {
            page.click("#change").await;
            lists(&page, "Office plants").await;
        }
        text_is(&page, "#account", "Ben").await;
        page.wait_for_cancelled(1).await;
        write.add_permits(1);
        load.add_permits(1);
        // The page has the whole answer of the old write before the checks.
        page.wait_for(
            "the answer of the old write",
            "performance.getEntriesByType('resource')\
             .some(entry => entry.name.endsWith('/api/items/1/status'))",
        )
        .await;
        page.click(&format!("{} .title", row(11))).await;
        text_is(&page, "#detail h2", "Office plants").await;
        text_is(&page, "#notice", "").await;
        page.expect(
            "nothing of the first account",
            "!document.body.textContent.includes('Laptop')",
        )
        .await;
        let writes = gate.logins("POST /api/items/1/status");
        assert_eq!(writes, ["Bearer demo-ada"]);
        assert_eq!(page.cancelled().len(), 1, "only the load");

        // The write arrived: the first account sees it.
        page.click("#change").await;
        lists(&page, "Laptop").await;
        text_is(&page, &format!("{} .status", row(1)), "approved").await;
        clean(&page, 0).await;
    }
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_refused_write_signs_out() {
    let (_server, page, gate) = open().await;
    enter(&page, 1, "Laptop").await;
    page.click(&format!("{} .title", row(1))).await;
    text_is(&page, "#detail h2", "Laptop").await;
    gate.answer("/api/items/1/status", StatusCode::UNAUTHORIZED);
    page.click(&format!("{} .approve", row(1))).await;
    text_is(
        &page,
        "#refused",
        "The server does not know this login any more. Sign in again.",
    )
    .await;
    page.expect("no session", "!document.querySelector('.session')")
        .await;
    // The island still works.
    enter(&page, 2, "Office plants").await;
    clean(&page, 1).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_dialog_saves_a_note_and_escape_closes_it() {
    let (_server, page, gate) = open().await;
    enter(&page, 1, "Laptop").await;
    page.click(&format!("{} .title", row(1))).await;
    text_is(&page, "#notes", "No notes.").await;
    page.click("#add-note").await;
    page.wait_for("a modal dialog", "!!document.querySelector('#note:modal')")
        .await;
    page.press("Escape").await;
    page.wait_for("no dialog", "!document.getElementById('note')")
        .await;

    page.click("#add-note").await;
    page.type_into("#note-text", "Which one?").await;
    let held = gate.hold("/api/items/1/notes", None);
    page.click("#save").await;
    text_is(&page, "#save", "Saving…").await;
    held.add_permits(1);
    page.wait_for("no dialog", "!document.getElementById('note')")
        .await;
    text_is(&page, "#notes", "Notes: Which one?").await;
    text_is(&page, "#notice", "The note is saved.").await;
    clean(&page, 0).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_notice_waits_under_the_pointer() {
    let (_server, page, _gate) = open().await;
    enter(&page, 1, "Laptop").await;
    page.click(&format!("{} .approve", row(1))).await;
    text_is(&page, "#notice", "\"Laptop\" is approved.").await;
    let pointer = |kind: &str| {
        format!(
            "document.getElementById('notice')\
             .dispatchEvent(new PointerEvent('{kind}', {{ pointerType: 'mouse' }}))"
        )
    };
    page.eval(&pointer("pointerenter")).await;
    page.eval("__clock.advance(60000)").await;
    text_is(&page, "#notice", "\"Laptop\" is approved.").await;
    page.eval(&pointer("pointerleave")).await;
    page.eval("__clock.advance(6000)").await;
    text_is(&page, "#notice", "").await;
    clean(&page, 0).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_list_that_did_not_load_can_be_tried_again() {
    let (_server, page, gate) = open().await;
    gate.answer("/api/items", StatusCode::BAD_GATEWAY);
    page.click(".enter").await;
    text_is(&page, "#list-state", "The list did not load.").await;
    gate.rule("/api/items", 1, None);
    page.click("#again").await;
    lists(&page, "Laptop").await;
    text_is(&page, "#list-state", "").await;
    clean(&page, 1).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_notice_stays_under_a_pointer_that_sent_no_event() {
    let (_server, page, _gate) = open().await;
    enter(&page, 1, "Laptop").await;
    page.click(&format!("{} .approve", row(1))).await;
    text_is(&page, "#notice", "\"Laptop\" is approved.").await;
    // The pointer is on the notice. To the island it is as if no
    // `pointerenter` came: the time goes on.
    page.click("#notice").await;
    page.eval("document.getElementById('notice').dispatchEvent(new PointerEvent('pointerleave'))")
        .await;
    page.eval("__clock.advance(6000)").await;
    text_is(&page, "#notice", "\"Laptop\" is approved.").await;
    page.click("#filter").await;
    page.eval("__clock.advance(6000)").await;
    text_is(&page, "#notice", "").await;
    clean(&page, 0).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn an_item_that_did_not_load_can_be_tried_again() {
    let (_server, page, gate) = open().await;
    enter(&page, 1, "Laptop").await;
    gate.answer("/api/items/1", StatusCode::BAD_GATEWAY);
    page.click(&format!("{} .title", row(1))).await;
    text_is(&page, "#detail-state", "This item did not load.").await;
    gate.rule("/api/items/1", 1, None);
    page.click("#detail-again").await;
    text_is(&page, "#detail h2", "Laptop").await;
    text_is(&page, "#detail-state", "").await;
    page.expect("no button", "!document.getElementById('detail-again')")
        .await;
    clean(&page, 1).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_note_without_an_answer_can_be_checked_from_its_dialog() {
    let (_server, page, gate) = open().await;
    enter(&page, 1, "Laptop").await;
    page.click(&format!("{} .title", row(1))).await;
    text_is(&page, "#notes", "No notes.").await;
    page.click("#add-note").await;
    page.type_into("#note-text", "Which one?").await;
    gate.answer("/api/items/1/notes", StatusCode::BAD_GATEWAY);
    page.expect("no button", "!document.getElementById('note-check')")
        .await;
    page.click("#save").await;
    text_is(
        &page,
        "#note .problem",
        "There is no answer. The note may be saved: check before you try again.",
    )
    .await;
    page.expect(
        "no state",
        "!document.getElementById('note-state')?.textContent",
    )
    .await;
    let held = gate.hold("/api/items/1", None);
    page.click("#note-check").await;
    came(&gate, "GET /api/items/1 ", 2).await;
    text_is(&page, "#note-state", "Loading…").await;
    held.add_permits(1);
    text_is(&page, "#note-state", "Loaded. No notes.").await;
    gate.answer("/api/items/1", StatusCode::BAD_GATEWAY);
    page.click("#note-check").await;
    text_is(&page, "#note-state", "The item did not load. Try again.").await;
    clean(&page, 2).await;
}

/// An event of a pointer that the test makes, with its `pointerType`.
async fn pointer(page: &Page, selector: &str, event: &str, kind: &str) {
    page.eval(&format!(
        "document.querySelector('{selector}').dispatchEvent(\
         new PointerEvent('{event}', {{ pointerType: '{kind}', bubbles: true }}))"
    ))
    .await;
}

/// The mouse stays on the notice: to the page that is the `:hover` that a touch
/// screen keeps after a tap. `tapped` gets the events of the tap.
async fn a_tap_does_not_keep_the_notice(tapped: &[(&str, &str)]) {
    let (_server, page, _gate) = open().await;
    enter(&page, 1, "Laptop").await;
    page.click(&format!("{} .approve", row(1))).await;
    text_is(&page, "#notice", "\"Laptop\" is approved.").await;
    page.click("#notice").await;
    pointer(&page, "#notice", "pointerleave", "mouse").await;
    for (selector, event) in tapped {
        pointer(&page, selector, event, "touch").await;
    }
    page.eval("__clock.advance(6000)").await;
    text_is(&page, "#notice", "").await;
    clean(&page, 0).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_touch_on_the_notice_does_not_keep_it() {
    a_tap_does_not_keep_the_notice(&[("#notice", "pointerenter")]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_tap_elsewhere_does_not_keep_the_notice_under_its_hover() {
    a_tap_does_not_keep_the_notice(&[("#filter", "pointerdown")]).await;
}
