//! The form script against pages that the example does not have. Run it with:
//! `cargo test -p todos --test forms -- --include-ignored`

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use weave::{App, Csp, PageRequest, PageResult, Security, View, view};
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
#[ignore = "needs Chromium or Firefox"]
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
#[ignore = "needs Chromium or Firefox"]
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
#[ignore = "needs Chromium or Firefox"]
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
#[ignore = "needs Chromium or Firefox"]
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
#[ignore = "needs Chromium or Firefox"]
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
#[ignore = "needs Chromium or Firefox"]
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

/// A page that is higher than the window, with a link to a place at its end.
fn long(title: &str, to: &str) -> View {
    let title = title.to_owned();
    let to = to.to_owned();
    let lines = vec![(); 100]
        .into_iter()
        .map(|()| view! { <p>"A line"</p> })
        .collect::<Vec<_>>();
    view! {
        <html lang="en">
            <head><title>"Long"</title></head>
            <body>
                <main>
                    <h1>{title}</h1>
                    <a id="to-notes" href="#notes">"Notes"</a>
                    <button id="tab" type="button">"Tab"</button>
                    <form id="form" method="post" action=to>
                        <input name="word"/>
                        <button type="submit">"Send"</button>
                    </form>
                    {lines}
                    <h2 id="notes">"Notes"</h2>
                </main>
            </body>
        </html>
    }
}

/// Opens `/long`. Its form leads to `/answer`, which shows another heading for
/// GET than for POST. The policy has the hash of the script.
async fn start_long() -> (TestServer, Page) {
    let (server, page, _) = start_slow().await;
    (server, page)
}

/// As `start_long`. While the value is true, `/long` and `/answer` do not
/// answer a GET.
async fn start_slow() -> (TestServer, Page, Arc<AtomicBool>) {
    let reads = Arc::new(AtomicUsize::new(0));
    let held = Arc::new(AtomicBool::new(false));
    let gate = |title: &'static str, to: &'static str| {
        let held = Arc::clone(&held);
        move |_: PageRequest| {
            let held = Arc::clone(&held);
            async move {
                while held.load(Ordering::SeqCst) {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
                long(title, to)
            }
        }
    };
    let app = App::new()
        .route("/long", gate("Long", "/answer"))
        .action("/long", |_: PageRequest| async {
            PageResult::from(long("Long answered", "/long"))
        })
        .route("/answer", gate("Read", "/long"))
        .action("/answer", |_: PageRequest| async {
            PageResult::from(long("Answered", "/long"))
        })
        // Only the first read has a form, and so the script.
        .route("/once", move |_: PageRequest| {
            let first = reads.fetch_add(1, Ordering::SeqCst) == 0;
            async move {
                if first {
                    long("Once", "/answer")
                } else {
                    view! { <html><head><title>"Gone"</title></head><body><main><h1>"Gone"</h1></main></body></html> }
                }
            }
        })
        .security(Security::new().csp(Csp::new()));
    let server = TestServer::start(app.into_router()).await;
    let page = Page::open().await;
    page.goto(&server.url("/long")).await;
    page.mark_window().await;
    (server, page, held)
}

/// The document is the one of `mark_window`, and no other one is on its way.
async fn loads_nothing(page: &Page, loaded: usize) {
    // A load that has started removes the value, and the wait then fails.
    page.eval("window.__quiet = false; setTimeout(() => { window.__quiet = true }, 300)")
        .await;
    page.wait_for("300 ms in the same document", "window.__quiet === true")
        .await;
    page.ensure(page.window_is_marked().await, "no full page load")
        .await;
    page.ensure(documents(page) == loaded, "no new document")
        .await;
}

/// The address, the heading, and whether the browser shows the notes.
async fn shows(page: &Page, address: &str, title: &str, notes: bool) {
    page.wait_for(
        "the address, the heading and the scroll position",
        &format!(
            "location.pathname + location.search + location.hash === '{address}' \
             && document.querySelector('h1')?.textContent === '{title}' \
             && (document.querySelector('#notes').getBoundingClientRect().top < innerHeight) === {notes}"
        ),
    )
    .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_link_inside_the_page_loads_nothing_and_neither_do_back_and_forward() {
    let (_server, page) = start_long().await;
    let loaded = documents(&page);
    page.type_into(FIELD, "kept").await;
    page.click("#to-notes").await;
    shows(&page, "/long#notes", "Long", true).await;
    loads_nothing(&page, loaded).await;

    page.eval("history.back()").await;
    shows(&page, "/long", "Long", false).await;
    loads_nothing(&page, loaded).await;

    page.eval("history.forward()").await;
    shows(&page, "/long#notes", "Long", true).await;
    loads_nothing(&page, loaded).await;
    page.expect(
        "the typed text",
        "document.querySelector('#form input').value === 'kept'",
    )
    .await;
    page.ensure(page.violations().is_empty(), "no violation")
        .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_link_inside_an_answer_loads_nothing_and_back_from_the_answer_loads_the_page() {
    let (_server, page) = start_long().await;
    let loaded = documents(&page);
    page.click(SEND).await;
    shows(&page, "/answer", "Answered", false).await;

    // Only the POST gives this answer, so a load would show another heading.
    page.click("#to-notes").await;
    shows(&page, "/answer#notes", "Answered", true).await;
    loads_nothing(&page, loaded).await;
    page.eval("history.back()").await;
    shows(&page, "/answer", "Answered", false).await;
    loads_nothing(&page, loaded).await;

    page.eval("history.back()").await;
    shows(&page, "/long", "Long", false).await;
    page.ensure(!page.window_is_marked().await, "a full page load")
        .await;
    page.eval("history.forward()").await;
    shows(&page, "/answer", "Read", false).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn back_from_an_answer_to_a_place_in_the_page_before_loads_that_page() {
    let (_server, page) = start_long().await;
    page.click("#to-notes").await;
    shows(&page, "/long#notes", "Long", true).await;
    page.click(SEND).await;
    shows(&page, "/answer", "Answered", false).await;
    page.eval("history.back()").await;
    page.wait_for(
        "the page before",
        "location.pathname + location.hash === '/long#notes' \
         && document.querySelector('h1')?.textContent === 'Long'",
    )
    .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn back_from_an_answer_with_the_same_path_keeps_the_answer() {
    let (_server, page) = start_long().await;
    let loaded = documents(&page);
    page.eval("document.querySelector('#form').setAttribute('action', '/long')")
        .await;
    page.click("#to-notes").await;
    shows(&page, "/long#notes", "Long", true).await;
    page.click(SEND).await;
    page.wait_for(
        "the answer",
        "location.pathname + location.hash === '/long' \
         && document.querySelector('h1')?.textContent === 'Long answered'",
    )
    .await;
    page.eval("history.back()").await;
    page.wait_for("the address", "location.hash === '#notes'")
        .await;
    loads_nothing(&page, loaded).await;
    page.expect(
        "the answer",
        "document.querySelector('h1').textContent === 'Long answered'",
    )
    .await;
}

/// The tests set the address as an island does.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_link_inside_the_page_loads_nothing_after_an_island_changed_the_query() {
    let (_server, page) = start_long().await;
    let loaded = documents(&page);
    page.eval("history.replaceState(null, '', '?filter=open')")
        .await;
    page.click("#to-notes").await;
    shows(&page, "/long?filter=open#notes", "Long", true).await;
    loads_nothing(&page, loaded).await;
    page.eval("history.back()").await;
    shows(&page, "/long?filter=open", "Long", false).await;
    loads_nothing(&page, loaded).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn back_from_a_query_that_an_island_added_at_a_click_loads_the_page() {
    let (_server, page) = start_long().await;
    page.eval(
        "document.querySelector('#tab').addEventListener('click', () => { \
         history.pushState(null, '', '?tab=2'); \
         document.querySelector('h1').textContent = 'Second tab' })",
    )
    .await;
    page.click("#tab").await;
    shows(&page, "/long?tab=2", "Second tab", false).await;
    page.eval("history.back()").await;
    shows(&page, "/long", "Long", false).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn forward_from_a_page_that_has_no_script_any_more_shows_the_right_page() {
    let (server, page) = start_long().await;
    page.goto(&server.url("/once")).await;
    page.click(SEND).await;
    shows(&page, "/answer", "Answered", false).await;

    let gone = "location.pathname === '/once' && !window.__weaveForms \
                && document.querySelector('h1')?.textContent === 'Gone'";
    page.eval("history.back()").await;
    page.wait_for("the page without the script", gone).await;
    page.eval("history.forward()").await;
    shows(&page, "/answer", "Read", false).await;

    page.eval("history.back()").await;
    page.wait_for("the page without the script again", gone)
        .await;
    page.eval("history.back()").await;
    shows(&page, "/long", "Long", false).await;
}

/// Goes Back, then moves again before the page of Back is there. The page does
/// it with a timer, because Chromium answers no `eval` in that time.
async fn back_then(page: &Page, next: &str) {
    page.eval(&format!(
        "addEventListener('popstate', () => setTimeout(() => {next}, 500), {{ once: true }}); \
         history.back()"
    ))
    .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_page_that_back_did_not_finish_stays_in_the_history() {
    let (server, page, held) = start_slow().await;
    page.goto(&server.url("/once")).await;
    page.click(SEND).await;
    shows(&page, "/answer", "Answered", false).await;
    page.click(SEND).await;
    shows(&page, "/long", "Long answered", false).await;

    // The post was the first request to this path.
    held.store(true, Ordering::SeqCst);
    back_then(&page, "history.back()").await;
    page.wait_for_requests("/answer", 2).await;
    page.wait_for(
        "the page before the one that waits",
        "location.pathname === '/once' && document.querySelector('h1')?.textContent === 'Gone'",
    )
    .await;
    held.store(false, Ordering::SeqCst);
    page.eval("history.forward()").await;
    shows(&page, "/answer", "Read", false).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn forward_while_back_waits_keeps_the_answer_and_back_still_works() {
    let (_server, page, held) = start_slow().await;
    let loaded = documents(&page);
    page.click(SEND).await;
    shows(&page, "/answer", "Answered", false).await;

    held.store(true, Ordering::SeqCst);
    back_then(&page, "history.forward()").await;
    page.wait_for_requests("/long", 2).await;
    page.wait_for("the entry of the answer", "location.pathname === '/answer'")
        .await;
    shows(&page, "/answer", "Answered", false).await;
    held.store(false, Ordering::SeqCst);
    // Only the page that Back asked for.
    loads_nothing(&page, loaded + 1).await;
    page.eval("history.back()").await;
    shows(&page, "/long", "Long", false).await;
    page.wait_for("the page of the server", "!window.__weaveMark")
        .await;
}

/// Firefox keeps one page for all entries that one document made. So Back to the
/// first entry gives the page that was kept for the last one.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn back_to_the_first_entry_does_not_show_the_page_kept_for_the_last_one() {
    let (_server, page) = start_long().await;
    page.click(SEND).await;
    shows(&page, "/answer", "Answered", false).await;
    page.eval("document.querySelector('#form').setAttribute('action', '/answer?page=2')")
        .await;
    page.click(SEND).await;
    shows(&page, "/answer?page=2", "Answered", false).await;

    page.eval("history.back()").await;
    shows(&page, "/answer", "Read", false).await;
    // The answer was in the first document, and this entry gets a new one.
    page.eval("history.forward()").await;
    shows(&page, "/answer?page=2", "Read", false).await;
    page.eval("history.back()").await;
    shows(&page, "/answer", "Read", false).await;
    page.eval("history.back()").await;
    shows(&page, "/long", "Long", false).await;
    page.eval("history.forward()").await;
    shows(&page, "/answer", "Read", false).await;
    page.eval("history.forward()").await;
    shows(&page, "/answer?page=2", "Read", false).await;
}

/// Firefox ends the requests of a page when a page load starts, also when the
/// load is dropped later (ADR 0029). Chromium does not, and the script must not
/// end them either.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn forward_while_back_waits_ends_only_what_the_browser_ended() {
    let (_server, page, held) = start_slow().await;
    page.click(SEND).await;
    shows(&page, "/answer", "Answered", false).await;
    page.on_path("/once", PostRule::Hold);
    page.eval(
        "window.request = 'waits'; fetch('/once').then(() => request = 'answered', \
         () => request = 'ended'); 0",
    )
    .await;
    page.wait_for_requests("/once", 1).await;

    held.store(true, Ordering::SeqCst);
    back_then(&page, "history.forward()").await;
    page.wait_for_requests("/long", 2).await;
    page.wait_for("the entry of the answer", "location.pathname === '/answer'")
        .await;
    shows(&page, "/answer", "Answered", false).await;
    held.store(false, Ordering::SeqCst);
    page.release_requests();
    let firefox = std::env::var("WEAVE_BROWSER").is_ok_and(|browser| browser == "firefox");
    let end = if firefox { "ended" } else { "answered" };
    page.wait_for("the request", &format!("window.request === '{end}'"))
        .await;
    shows(&page, "/answer", "Answered", false).await;
}

/// The answer to the page load of Back is 204, so the page stays. A move inside
/// the page ends nothing that started after that.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_load_of_back_that_is_over_ends_no_later_request() {
    let (_server, page) = start_long().await;
    page.click(SEND).await;
    shows(&page, "/answer", "Answered", false).await;
    let empty = PostRule::Answer {
        status: 204,
        body: String::new(),
    };
    page.on_path("/long", empty);
    page.eval("setTimeout(() => history.back())").await;
    page.wait_for_requests("/long", 2).await;
    page.wait_for(
        "the page that stays",
        "location.pathname === '/long' && document.querySelector('h1')?.textContent === 'Answered'",
    )
    .await;
    page.eval("new Promise(done => setTimeout(done, 300))")
        .await;
    page.on_path("/once", PostRule::Hold);
    page.eval(
        "window.request = 'waits'; fetch('/once').then(() => request = 'answered', \
         () => request = 'ended'); 0",
    )
    .await;
    page.wait_for_requests("/once", 1).await;
    page.click("#to-notes").await;
    page.wait_for("the place in the page", "location.hash === '#notes'")
        .await;
    page.release_requests();
    page.wait_for("the answer", "window.request === 'answered'")
        .await;
}

/// The script loads a kept page again only when it is the wrong one.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_kept_page_of_its_own_entry_is_not_loaded_again() {
    let (_server, page) = start_long().await;
    page.type_into(FIELD, "kept").await;
    page.eval("location.assign('about:blank')").await;
    page.wait_for("the other page", "location.href === 'about:blank'")
        .await;
    page.eval("history.back()").await;
    shows(&page, "/long", "Long", false).await;
    page.eval("new Promise(done => setTimeout(done, 300))")
        .await;
    page.ensure(page.window_is_marked().await, "the kept page")
        .await;
    page.expect(
        "the typed text",
        "document.querySelector('#form input').value === 'kept'",
    )
    .await;
}

/// A browser without the Navigation API, such as Firefox before 147. A click
/// while the page of Back loads does not mean that the user stays, so the page
/// that is left and shown again is still loaded.
async fn forward_after_a_click_while_back_waited(on: &str, after: (&str, &str)) {
    let (server, page, held) = start_slow().await;
    page.run_before_load("Object.defineProperty(window, 'navigation', { value: undefined })")
        .await;
    page.goto(&server.url("/long")).await;
    page.expect("no Navigation API", "window.navigation === undefined")
        .await;
    page.click(SEND).await;
    shows(&page, "/answer", "Answered", false).await;
    page.mark_window().await;

    held.store(true, Ordering::SeqCst);
    back_then(&page, &format!("document.querySelector('{on}').click()")).await;
    // The page load before the test, the one of `goto` and the one of Back.
    page.wait_for_requests("/long", 3).await;
    tokio::time::sleep(Duration::from_millis(800)).await;
    held.store(false, Ordering::SeqCst);
    page.wait_for("the page of Back", "!window.__weaveMark")
        .await;
    shows(&page, "/long", "Long", false).await;
    page.eval("history.forward()").await;
    page.eval("new Promise(done => setTimeout(done, 300))")
        .await;
    // Without the scroll position: Firefox keeps the one of the click.
    heading(&page, after.1).await;
    page.expect(
        "the address",
        &format!("location.pathname === '{}'", after.0),
    )
    .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn forward_after_a_click_while_back_waited_shows_the_right_page() {
    forward_after_a_click_while_back_waited("h1", ("/answer", "Read")).await;
}

/// This click fires `popstate` too. In Chromium it adds an entry, as on each
/// page, so there is no page to go Forward to. Firefox adds none while a page
/// load waits.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn forward_after_a_click_on_a_place_while_back_waited_shows_the_right_page() {
    let firefox = std::env::var("WEAVE_BROWSER").is_ok_and(|browser| browser == "firefox");
    let after = if firefox {
        ("/answer", "Read")
    } else {
        ("/long", "Long")
    };
    forward_after_a_click_while_back_waited("#to-notes", after).await;
}
