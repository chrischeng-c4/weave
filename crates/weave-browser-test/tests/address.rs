//! The address after a form post, with and without the form script (ADR 0011,
//! decision 15). Run with:
//! `cargo test -p weave-browser-test --test address -- --include-ignored`

use weave::{App, Csp, PageRequest, PageResult, Security, View, view};
use weave_browser_test::{Page, PostRule, TestServer};

/// The prefix of the app.
const BASE: &str = "/app";

/// Every page has the same forms. `#here` has no `action`.
fn page(request: &PageRequest, title: &str) -> View {
    let title = title.to_owned();
    let other = request.href("/other");
    let query = request.href("/other?step=2");
    let refused = request.href("/refused");
    let moved = request.href("/moved");
    view! {
        <html>
            <head><title>"Address"</title></head>
            <body>
                <main>
                    <h1>{title}</h1>
                    <form method="post" id="here">
                        <input name="word"/>
                        <button type="submit" id="own">"Own"</button>
                        <button type="submit" id="empty" formaction="">"Empty"</button>
                        <button type="submit" id="button" formaction=other.clone()>"Button"</button>
                    </form>
                    <form method="post" action=other><button type="submit" id="other">"Other"</button></form>
                    <form method="post" action=query><button type="submit" id="query">"Query"</button></form>
                    <form method="post" action=refused><button type="submit" id="refused">"Refused"</button></form>
                    <form method="post" action=moved><button type="submit" id="moved">"Moved"</button></form>
                </main>
            </body>
        </html>
    }
}

/// The title of an answer says which action ran, and with which query.
fn answered(request: &PageRequest, route: &str) -> View {
    let step = request.query("step").unwrap_or("-").to_owned();
    page(request, &format!("Post {route} {step}"))
}

fn app() -> App {
    App::new()
        .route("/", |request: PageRequest| async move {
            page(&request, "Get /")
        })
        .action("/", |request: PageRequest| async move {
            PageResult::from(answered(&request, "/"))
        })
        .route("/other", |request: PageRequest| async move {
            page(&request, "Get /other")
        })
        .action("/other", |request: PageRequest| async move {
            PageResult::from(answered(&request, "/other"))
        })
        .route("/refused", |request: PageRequest| async move {
            page(&request, "Get /refused")
        })
        .action("/refused", |request: PageRequest| async move {
            PageResult::from(answered(&request, "/refused")).status(422)
        })
        .route("/moved", |request: PageRequest| async move {
            page(&request, "Get /moved")
        })
        .action("/moved", |_: PageRequest| async {
            PageResult::Redirect("/other".to_owned())
        })
        .base_path_nested(BASE)
        .security(Security::new().csp(Csp::new()))
}

async fn start(javascript: bool, path: &str) -> (TestServer, Page) {
    let server = TestServer::start(app().into_router()).await;
    let page = Page::open().await;
    if !javascript {
        page.disable_javascript().await;
    }
    page.goto(&server.url(path)).await;
    page.mark_window().await;
    (server, page)
}

/// The path, the query and the fragment of the address.
const ADDRESS: &str = "location.pathname + location.search + location.hash";

/// Waits for the answer, then checks the address.
async fn shows(page: &Page, title: &str, address: &str) {
    page.wait_for(
        "the answer",
        &format!(
            "document.readyState === 'complete' && document.querySelector('h1')?.textContent === '{title}'"
        ),
    )
    .await;
    page.expect("the address", &format!("{ADDRESS} === '{address}'"))
        .await;
}

async fn entries(page: &Page) -> u64 {
    page.eval("history.length")
        .await
        .as_u64()
        .expect("a number")
}

/// Presses a button of `/app/`, then posts the form without an `action` of the
/// answer. `route` is the action that must run.
async fn post_twice(javascript: bool, button: &str, address: &str, route: &str, step: &str) {
    let (_server, page) = start(javascript, "/app/").await;
    page.click(button).await;
    shows(&page, &format!("Post {route} {step}"), address).await;
    let after = entries(&page).await;
    // The same title comes again, so mark the old content.
    page.eval("document.querySelector('h1').setAttribute('data-old', '')")
        .await;
    page.click("#own").await;
    page.wait_for(
        "the second answer",
        "document.readyState === 'complete' && document.querySelector('h1:not([data-old])')",
    )
    .await;
    shows(&page, &format!("Post {route} {step}"), address).await;
    page.ensure(page.posts().len() == 2, "two posts").await;
    if javascript {
        page.ensure(
            entries(&page).await == after,
            "no entry for the same address",
        )
        .await;
        page.ensure(page.window_is_marked().await, "no full page load")
            .await;
    }
    page.ensure(page.violations().is_empty(), "no violation")
        .await;
}

async fn both(button: &str, address: &str, route: &str, step: &str) {
    post_twice(false, button, address, route, step).await;
    post_twice(true, button, address, route, step).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_address_follows_the_action_of_a_form() {
    both("#other", "/app/other", "/other", "-").await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_address_follows_the_formaction_of_a_button() {
    both("#button", "/app/other", "/other", "-").await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_address_has_the_query_of_the_action() {
    both("#query", "/app/other?step=2", "/other", "2").await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_address_follows_an_answer_with_422() {
    both("#refused", "/app/refused", "/refused", "-").await;
}

/// An empty `formaction` posts to the address of the page.
async fn an_empty_formaction(javascript: bool) {
    let (_server, page) = start(javascript, "/app/other?step=3").await;
    page.click("#empty").await;
    shows(&page, "Post /other 3", "/app/other?step=3").await;
    page.ensure(page.posts().len() == 1, "one post").await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn an_empty_formaction_posts_to_the_page_with_javascript() {
    an_empty_formaction(true).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn an_empty_formaction_posts_to_the_page_without_javascript() {
    an_empty_formaction(false).await;
}

async fn a_redirect(javascript: bool) {
    let (_server, page) = start(javascript, "/app/").await;
    page.click("#moved").await;
    shows(&page, "Get /other", "/app/other").await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_address_follows_a_redirect_with_javascript() {
    a_redirect(true).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_address_follows_a_redirect_without_javascript() {
    a_redirect(false).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_address_is_new_before_the_swap_and_the_heading_has_the_focus() {
    let (_server, page) = start(true, "/app/").await;
    page.eval(&format!(
        "document.addEventListener('weave:before-swap', () => {{ window.__before = {ADDRESS} }})"
    ))
    .await;
    page.click("#other").await;
    shows(&page, "Post /other -", "/app/other").await;
    page.expect(
        "the address at the swap",
        "window.__before === '/app/other'",
    )
    .await;
    // The path changed, so the focus does not go to a field of the form.
    page.wait_for(
        "the focus on the heading",
        "document.activeElement === document.querySelector('h1')",
    )
    .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn back_and_forward_work_after_a_post_to_another_route() {
    let (_server, page) = start(true, "/app/").await;
    page.click("#other").await;
    shows(&page, "Post /other -", "/app/other").await;
    page.eval("history.back()").await;
    shows(&page, "Get /", "/app/").await;
    page.eval("history.forward()").await;
    shows(&page, "Get /other", "/app/other").await;
}

/// A post that is not swapped leaves the address.
async fn keeps_the_address(rule: PostRule, error: &str) {
    let (_server, page) = start(true, "/app/").await;
    let before = entries(&page).await;
    page.on_post(rule);
    page.click("#other").await;
    page.wait_for(
        "the error state",
        &format!("document.querySelector('[data-weave-error=\"{error}\"]')"),
    )
    .await;
    shows(&page, "Get /", "/app/").await;
    page.ensure(entries(&page).await == before, "no entry")
        .await;
}

fn answer(status: u16) -> PostRule {
    PostRule::Answer {
        status,
        body: "<main><h1>No</h1></main>".to_owned(),
    }
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_refused_origin_keeps_the_address() {
    keeps_the_address(answer(403), "403").await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_body_that_is_too_large_keeps_the_address() {
    keeps_the_address(answer(413), "413").await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_lost_connection_keeps_the_address() {
    keeps_the_address(PostRule::Fail, "network").await;
}
