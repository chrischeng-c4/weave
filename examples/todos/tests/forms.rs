//! The form script against pages that the example does not have. Run it with:
//! `cargo test -p todos --test forms -- --include-ignored`

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use weave::{App, PageRequest, PageResult, View, view};
use weave_browser_test::{Page, PostRule, TestServer};

const SEND: &str = "#form button";
const FIELD: &str = "#form input";

/// A page with a field outside `<main>`, and a form of its own there.
fn page(title: &str, to: &str) -> View {
    let title = title.to_owned();
    let to = to.to_owned();
    view! {
        <html lang="en">
            <head><title>"Forms"</title></head>
            <body>
                <nav>
                    <input id="outside"/>
                    <form id="side" method="post" action="/same">
                        <input name="side"/>
                        <button type="submit">"Side"</button>
                    </form>
                </nav>
                <main>
                    <h1>{title}</h1>
                    <form id="form" method="post" action=to>
                        <input name="word"/>
                        <button type="submit">"Send"</button>
                    </form>
                </main>
            </body>
        </html>
    }
}

async fn redirect_to_other(_: PageRequest) -> PageResult {
    PageResult::Redirect("/other".to_owned())
}

async fn redirect_to_broken(_: PageRequest) -> PageResult {
    PageResult::Redirect("/broken".to_owned())
}

async fn start(path: &str) -> (TestServer, Page) {
    let posts = Arc::new(AtomicUsize::new(0));
    let app = App::new()
        // The test of the time limit needs a server that never answers.
        .timeout(None)
        .route("/hangs", |_: PageRequest| async { page("Hangs", "/hangs") })
        .action("/hangs", move |_: PageRequest| {
            let first = posts.fetch_add(1, Ordering::SeqCst) == 0;
            async move {
                if first {
                    std::future::pending::<()>().await;
                }
                PageResult::from(page("Answered", "/hangs"))
            }
        })
        .route("/", |_: PageRequest| async { page("Start", "/") })
        .action("/", redirect_to_other)
        .route("/same", |_: PageRequest| async { page("Same", "/same") })
        .action("/same", |_: PageRequest| async {
            PageResult::from(page("Answered", "/same"))
        })
        .route("/to-broken", |_: PageRequest| async {
            page("To broken", "/to-broken")
        })
        .action("/to-broken", redirect_to_broken)
        .route("/other", |_: PageRequest| async { page("Other", "/other") })
        .route("/broken", |_: PageRequest| async {
            PageResult::from(page("Broken", "/broken")).status(500)
        });
    let server = TestServer::start(app.into_router()).await;
    let page = Page::open().await;
    page.goto(&server.url(path)).await;
    (server, page)
}

async fn heading(page: &Page, text: &str) {
    page.wait_for(
        "the new heading",
        &format!("document.querySelector('h1')?.textContent === '{text}'"),
    )
    .await;
}

fn documents(page: &Page) -> usize {
    page.requests()
        .iter()
        .filter(|request| request.kind == "Document")
        .count()
}

#[tokio::test]
#[ignore = "needs Chromium"]
async fn a_redirect_to_another_page_shows_it_and_focuses_its_heading() {
    let (_server, page) = start("/").await;
    let loaded = documents(&page);
    page.mark_window().await;
    page.click(SEND).await;
    heading(&page, "Other").await;
    page.expect("the address", "location.pathname === '/other'")
        .await;
    page.wait_for(
        "the focus on the heading",
        "document.activeElement === document.querySelector('h1')",
    )
    .await;
    page.ensure(page.window_is_marked().await, "no full page load")
        .await;
    page.ensure(documents(&page) == loaded, "no new document")
        .await;
}

#[tokio::test]
#[ignore = "needs Chromium"]
async fn a_followed_redirect_to_an_error_page_is_opened() {
    let (_server, page) = start("/to-broken").await;
    page.mark_window().await;
    page.click(SEND).await;
    heading(&page, "Broken").await;
    page.wait_for(
        "a full load of the error page",
        "location.pathname === '/broken' && !window.__weaveMark && document.readyState === 'complete'",
    )
    .await;
    page.ensure(page.status() == Some(500), "the status 500")
        .await;
}

#[tokio::test]
#[ignore = "needs Chromium"]
async fn an_unexpected_status_keeps_the_text_and_marks_the_form() {
    let (_server, page) = start("/same").await;
    page.eval(
        "document.addEventListener('weave:error', e => { window.__failed = [e.target.id, e.detail.status].join() })",
    )
    .await;
    page.on_post(PostRule::Answer {
        status: 403,
        body: "<main><h1>Forbidden</h1></main>".to_owned(),
    });
    page.type_into(FIELD, "kept").await;
    page.click(SEND).await;
    page.wait_for(
        "the error state",
        "document.querySelector('#form').getAttribute('data-weave-error') === '403'",
    )
    .await;
    page.expect("the event on the form", "window.__failed === 'form,403'")
        .await;
    page.expect(
        "the same page with the text",
        "document.querySelector('h1').textContent === 'Same' && document.querySelector('#form input').value === 'kept'",
    )
    .await;

    page.on_post(PostRule::Send);
    page.click(SEND).await;
    heading(&page, "Answered").await;
    page.expect(
        "no error state",
        "!document.querySelector('[data-weave-error]')",
    )
    .await;
}

#[tokio::test]
#[ignore = "needs Chromium"]
async fn the_error_state_is_removed_when_the_next_post_starts() {
    let (_server, page) = start("/same").await;
    page.on_post(PostRule::Fail);
    // The form outside `<main>` is not replaced, so only the script can
    // remove the attribute.
    page.click("#side button").await;
    page.wait_for(
        "the error state",
        "document.querySelector('#side[data-weave-error]')",
    )
    .await;
    page.on_post(PostRule::Hold);
    page.click("#side button").await;
    page.wait_for_posts(2).await;
    page.expect(
        "no error state while sending",
        "!document.querySelector('[data-weave-error]')",
    )
    .await;
    page.release_posts();
    heading(&page, "Answered").await;
}

#[tokio::test]
#[ignore = "needs Chromium"]
async fn the_focus_stays_where_the_user_moved_it_outside_the_region() {
    let (_server, page) = start("/same").await;
    page.on_post(PostRule::Hold);
    page.click(SEND).await;
    page.wait_for_posts(1).await;
    page.click("#outside").await;
    page.release_posts();
    heading(&page, "Answered").await;
    page.expect(
        "the focus outside",
        "document.activeElement.id === 'outside'",
    )
    .await;

    // A form outside the region stays, and keeps the focus.
    page.click("#side input").await;
    page.eval("window.__main = document.querySelector('main')")
        .await;
    page.press("Enter").await;
    page.wait_for(
        "a new main",
        "document.querySelector('main') !== window.__main",
    )
    .await;
    page.expect(
        "the focus in the side form",
        "document.activeElement.name === 'side'",
    )
    .await;
}

#[tokio::test]
#[ignore = "needs Chromium"]
async fn a_post_without_an_answer_is_aborted_and_can_be_sent_again() {
    let (_server, page) = start("/hangs").await;
    // The limit of 60 seconds becomes a short one. Other timers stay.
    page.eval(
        "const real = window.setTimeout; \
         window.setTimeout = (run, ms, ...rest) => real(run, ms === 60000 ? 300 : ms, ...rest); \
         document.addEventListener('weave:error', e => { window.__failed = [e.target.id, e.detail.status].join() })",
    )
    .await;
    page.type_into(FIELD, "kept").await;
    page.click(SEND).await;
    page.wait_for(
        "the error state",
        "document.querySelector('#form').getAttribute('data-weave-error') === 'network'",
    )
    .await;
    page.expect(
        "the event, the text and no sending state",
        "window.__failed === 'form,0' && document.querySelector('#form input').value === 'kept' \
         && !document.querySelector('[aria-busy], [aria-disabled]')",
    )
    .await;
    page.ensure(page.posts().len() == 1, "no post by itself")
        .await;

    page.click(SEND).await;
    heading(&page, "Answered").await;
    page.ensure(page.posts().len() == 2, "a second post").await;
}
