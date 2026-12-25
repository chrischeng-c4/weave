//! The form of the example in a real browser. Run it with:
//! `cargo test -p todos --test browser -- --include-ignored`

use weave_browser_test::{Page, PostRule, TestServer};

const FIELD: &str = "input[name=item]";
const BUTTON: &str = "button[type=submit]";

/// The value of the field.
const TYPED: &str = "document.querySelector('input[name=item]').value";
/// The list has this one item.
const MILK: &str = "[...document.querySelectorAll('li')].map(e => e.textContent).join() === 'Milk'";
const NOTICES: &str = "document.querySelectorAll('.notice').length";

/// A new server with an empty list, and a new browser.
async fn start() -> (TestServer, Page) {
    let server = TestServer::start(todos::server::server().into_router()).await;
    (server, Page::open().await)
}

/// The same, with the browser on the page of the list.
async fn todos() -> (TestServer, Page) {
    let (server, page) = start().await;
    page.goto(&server.url("/")).await;
    (server, page)
}

async fn add(page: &Page, item: &str) {
    page.type_into(FIELD, item).await;
    page.click(BUTTON).await;
}

async fn expect_added(page: &Page) {
    page.wait_for("the item in the list", MILK).await;
    page.expect(
        "the notice once",
        &format!("{NOTICES} === 1 && document.querySelector('.notice').textContent === 'Added.'"),
    )
    .await;
}

/// The page shows the error and the list stays empty.
async fn expect_refused(page: &Page, problem: &str) {
    page.wait_for(
        "the error text",
        &format!("document.querySelector('.problem')?.textContent === '{problem}'"),
    )
    .await;
    page.expect("an empty list", "!document.querySelector('li')")
        .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn an_added_item_shows_with_the_notice_one_time() {
    let (_server, page) = todos().await;
    add(&page, "Milk").await;
    expect_added(&page).await;

    page.reload().await;
    page.expect("the item after a reload", MILK).await;
    page.expect("no notice after a reload", &format!("{NOTICES} === 0"))
        .await;
    page.ensure(page.posts().len() == 1, "one post").await;
}

// The server trims the item before it checks it, so the field comes back
// empty and not with the spaces.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn an_item_of_only_spaces_is_refused() {
    let (_server, page) = todos().await;
    page.mark_window().await;
    add(&page, "   ").await;
    expect_refused(&page, "Type an item first.").await;
    page.expect("an empty field", &format!("{TYPED} === ''"))
        .await;
    page.ensure(
        page.window_is_marked().await,
        "422 validation updates in place without reloading",
    )
    .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_refused_item_stays_in_the_field() {
    let (_server, page) = todos().await;
    page.mark_window().await;
    // The browser stops at `maxlength`, so the test removes it to reach the
    // check of the server.
    page.eval("document.querySelector('input[name=item]').removeAttribute('maxlength')")
        .await;
    let long = "x".repeat(101);
    add(&page, &long).await;
    expect_refused(&page, "The item is too long.").await;
    page.expect("the typed text", &format!("{TYPED} === '{long}'"))
        .await;
    page.ensure(
        page.window_is_marked().await,
        "422 validation updates in place without reloading",
    )
    .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_form_works_without_javascript() {
    let (server, page) = start().await;
    page.disable_javascript().await;
    page.goto(&server.url("/")).await;
    page.mark_window().await;
    add(&page, "Milk").await;
    expect_added(&page).await;
    page.ensure(
        !page.window_is_marked().await,
        "a full page load when JavaScript is off",
    )
    .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_refused_item_has_status_422_without_javascript() {
    let (server, page) = start().await;
    page.disable_javascript().await;
    page.goto(&server.url("/")).await;
    add(&page, "   ").await;
    expect_refused(&page, "Type an item first.").await;
    page.ensure(page.status() == Some(422), "the status 422")
        .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_policy_blocks_nothing_of_the_page() {
    let (_server, page) = todos().await;
    add(&page, "Milk").await;
    expect_added(&page).await;
    add(&page, "   ").await;
    page.wait_for("the error text", "document.querySelector('.problem')")
        .await;
    page.ensure(page.violations().is_empty(), "no violation")
        .await;

    // Without a policy there is no violation either. So the page must block a
    // script that the test adds.
    page.eval(
        "document.body.append(Object.assign(document.createElement('script'), { text: '0' }))",
    )
    .await;
    page.wait_for_violation().await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_post_updates_the_page_without_a_full_reload() {
    let (_server, page) = todos().await;
    let initial_documents = page
        .requests()
        .into_iter()
        .filter(|request| request.kind == "Document")
        .count();
    page.mark_window().await;
    add(&page, "Milk").await;
    expect_added(&page).await;
    page.ensure(
        page.window_is_marked().await,
        "window stays marked (no full page load)",
    )
    .await;
    let final_documents = page
        .requests()
        .into_iter()
        .filter(|request| request.kind == "Document")
        .count();
    page.ensure(
        final_documents == initial_documents,
        "no new Document navigation request",
    )
    .await;
}

/// The field has the focus.
const FOCUSED: &str = "document.activeElement === document.querySelector('input[name=item]')";
const OFFLINE: &str = "Could not reach the server. Your text is still here. Try again.";
const FAILED: &str = "The server had a problem. Your text is still here. Try again.";

/// The page shows the text, to the eye and not only in the HTML.
fn shows(text: &str) -> String {
    format!("document.body.innerText.includes('{text}')")
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn sending_shows_on_the_button_and_two_fast_submits_send_one_post() {
    let (_server, page) = todos().await;
    page.expect("no sending text", &format!("!{}", shows("Adding…")))
        .await;
    page.on_post(PostRule::Hold);
    add(&page, "Milk").await;
    page.wait_for_posts(1).await;
    page.click(BUTTON).await;
    page.eval("document.querySelector('form').requestSubmit()")
        .await;
    page.wait_for(
        "the sending state",
        "document.querySelector('form').getAttribute('aria-busy') === 'true' \
         && document.querySelector('button').getAttribute('aria-disabled') === 'true'",
    )
    .await;
    page.expect(
        "the button and the field of the design",
        &format!(
            "{} && document.querySelector('button').innerText === 'Adding…' \
             && getComputedStyle(document.querySelector('button')).backgroundColor === 'rgb(224, 224, 224)' \
             && {TYPED} === 'Milk'",
            shows("Adding…")
        ),
    )
    .await;

    page.release_posts();
    expect_added(&page).await;
    page.expect(
        "the button works again",
        "!document.querySelector('[aria-busy], [aria-disabled]') \
         && document.querySelector('button').innerText === 'Add'",
    )
    .await;
    // A later post shows that no second one was waiting.
    add(&page, "Eggs").await;
    page.wait_for("both items", "document.querySelectorAll('li').length === 2")
        .await;
    page.ensure(page.posts().len() == 2, "two posts").await;
    page.ensure(page.violations().is_empty(), "no violation")
        .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_pressed_button_is_sent() {
    let (_server, page) = todos().await;
    page.eval("Object.assign(document.querySelector('button'), { name: 'via', value: 'button' })")
        .await;
    add(&page, "Milk").await;
    expect_added(&page).await;
    let body = page.posts()[0].body.clone();
    page.ensure(
        body.as_deref() == Some("item=Milk&via=button"),
        "the button in the body",
    )
    .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn after_an_added_item_the_field_has_the_focus() {
    let (_server, page) = todos().await;
    add(&page, "Milk").await;
    expect_added(&page).await;
    page.wait_for("the focus in the field", FOCUSED).await;
    page.expect("an empty field", &format!("{TYPED} === ''"))
        .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_field_that_is_not_valid_is_marked_and_has_the_focus() {
    let (_server, page) = todos().await;
    add(&page, "   ").await;
    expect_refused(&page, "Type an item first.").await;
    page.wait_for("the focus in the field", FOCUSED).await;
    page.expect(
        "the mark of the design",
        "document.activeElement.getAttribute('aria-invalid') === 'true' \
         && getComputedStyle(document.activeElement).borderTopColor === 'rgb(183, 28, 28)'",
    )
    .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn without_a_connection_the_text_stays_and_can_be_sent_again() {
    let (_server, page) = todos().await;
    page.expect(
        "no error text",
        &format!("!{} && !{}", shows(OFFLINE), shows(FAILED)),
    )
    .await;
    page.eval(
        "document.addEventListener('weave:error', e => { window.__failed = e.detail.status })",
    )
    .await;
    page.on_post(PostRule::Fail);
    add(&page, "Milk").await;
    page.wait_for("the message", &shows(OFFLINE)).await;
    page.expect(
        "the error state, the event and the text",
        &format!(
            "document.querySelector('form').getAttribute('data-weave-error') === 'network' \
             && window.__failed === 0 && {TYPED} === 'Milk' && !{} \
             && !document.querySelector('[aria-busy], [aria-disabled]')",
            shows(FAILED)
        ),
    )
    .await;
    page.eval("new Promise(done => setTimeout(done, 300))")
        .await;
    page.ensure(page.posts().len() == 1, "no post by itself")
        .await;

    page.on_post(PostRule::Send);
    page.click(BUTTON).await;
    expect_added(&page).await;
    page.expect("no error text", &format!("!{}", shows(OFFLINE)))
        .await;
    page.ensure(page.violations().is_empty(), "no violation")
        .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_server_error_has_its_own_text() {
    let (_server, page) = todos().await;
    page.on_post(PostRule::Answer {
        status: 500,
        body: "<main>Broken</main>".to_owned(),
    });
    add(&page, "Milk").await;
    page.wait_for("the message", &shows(FAILED)).await;
    page.expect(
        "the text stays and the page too",
        &format!(
            "{TYPED} === 'Milk' && !{} && !{}",
            shows(OFFLINE),
            shows("Broken")
        ),
    )
    .await;
    page.ensure(page.violations().is_empty(), "no violation")
        .await;
}
