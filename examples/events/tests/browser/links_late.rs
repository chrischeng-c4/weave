//! The late parts of an answer to a click or to Back (ADR 0031, decision 14).
//!
//! Each of the two boundaries of `/slow` waits until the test opens its gate,
//! and counts when the server drops it before that.

use std::future::Future;
use std::io;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::header;
use axum::middleware::{Next, from_fn_with_state};
use axum::response::Response;
use events::islands::status::{Status, StatusProps};
use futures_util::{StreamExt, stream};
use tokio::sync::watch;
use weave::{App, Csp, PageRequest, PageResult, Security, Suspense, SuspenseProps, View, el, view};
use weave_browser_test::{Page, TestServer};

use super::hub::Hub;
use super::links::{
    Base, Site, WATCH, documents, feeds, follow, heading, positions, ready, same_document,
    scroll_to, settle, site,
};
use super::{clean, island_ready, pkg_dir};

weave::styles!(boxes, "css/links.css");
weave::styles!(late, "css/part.css");

const PATIENCE: Duration = Duration::from_secs(20);

#[derive(Clone)]
struct Gates {
    one: Arc<watch::Sender<bool>>,
    two: Arc<watch::Sender<bool>>,
    /// The futures that the server dropped while they waited.
    dropped: Arc<watch::Sender<usize>>,
    /// Breaks the connection of each answer of `/slow`.
    cut: Arc<watch::Sender<bool>>,
    /// Holds back the answer of `/tail-next` from its `<footer>` on.
    footer: Arc<watch::Sender<bool>>,
}

/// Counts a future that is dropped before its gate is open.
struct Waiting(Option<Arc<watch::Sender<usize>>>);

impl Drop for Waiting {
    fn drop(&mut self) {
        if let Some(dropped) = self.0.take() {
            dropped.send_modify(|count| *count += 1);
        }
    }
}

impl Gates {
    fn new() -> Self {
        Self {
            one: Arc::new(watch::Sender::new(false)),
            two: Arc::new(watch::Sender::new(false)),
            dropped: Arc::new(watch::Sender::new(0)),
            cut: Arc::new(watch::Sender::new(false)),
            footer: Arc::new(watch::Sender::new(false)),
        }
    }

    fn open(&self) {
        self.one.send_replace(true);
        self.two.send_replace(true);
    }

    fn close(&self) {
        self.one.send_replace(false);
        self.two.send_replace(false);
    }

    /// `view`, when the gate is open.
    fn content(
        &self,
        gate: &Arc<watch::Sender<bool>>,
        view: View,
    ) -> impl Future<Output = View> + Send + 'static + use<> {
        let mut open = gate.subscribe();
        let dropped = Arc::clone(&self.dropped);
        async move {
            // A gate that is open now is not waited for, so the page is whole.
            if !*open.borrow() {
                let mut waiting = Waiting(Some(dropped));
                let _ = open.wait_for(|open| *open).await;
                waiting.0 = None;
            }
            view
        }
    }

    async fn wait_for_dropped(&self, count: usize) {
        let mut dropped = self.dropped.subscribe();
        tokio::time::timeout(PATIENCE, dropped.wait_for(|now| *now >= count))
            .await
            .expect("the server drops the futures")
            .expect("the gates");
    }
}

fn home(site: &Site) -> View {
    let body = view! {
        <h1>"Home"</h1>
        {site.link("to-slow", "/slow")}
        {site.link("to-anchor", "/slow#late-end")}
        {site.link("to-risky", "/risky")}
        <div class=boxes::tall></div>
    };
    site.page("console", "/", "Home", body)
}

fn slow(site: &Site, gates: &Gates) -> View {
    let feed = "/page-feed".to_owned();
    let one = view! {
        <p id="one" class=late::part>"one"</p>
        <div id="status"><Status url=feed act="".to_owned()/></div>
        <div class=boxes::tall></div>
    };
    let two = view! {
        <p id="two">"two"</p>
        <div class=boxes::tall></div>
        <p id="late-end">"end"</p>
        <div class=boxes::tall></div>
    };
    let (one, two) = (
        gates.content(&gates.one, one),
        gates.content(&gates.two, two),
    );
    let action = site.url("/slow");
    let body = view! {
        <h1>"Slow"</h1>
        <a id="hash" href="#wait-one">"here"</a>
        {site.link("home", "/")}
        <form method="post" action=action><button id="send">"Send"</button></form>
        <Suspense fallback=view! { <p id="wait-one">"wait one"</p> } content={one}/>
        <Suspense fallback=view! { <p id="wait-two">"wait two"</p> } content={two}/>
    };
    site.page("console", "/slow", "Slow", body)
}

/// A late part with what a whole page would run or load, and what it would not.
fn risky(site: &Site, gates: &Gates) -> View {
    let pixel = site.url("/late-pixel");
    let one = view! {
        <p id="one">"one"</p>
        <script>"window.ran = 1"</script>
        <script type="module">"window.ran = 2"</script>
        <script id="data" type="application/ld+json">"{\"a\":\"<noscript>\"}"</script>
        <noscript><img src=pixel/></noscript>
    };
    let one = gates.content(&gates.one, one);
    let body = view! {
        <h1>"Risky"</h1>
        <Suspense fallback=view! { <p id="wait-one">"wait one"</p> } content={one}/>
    };
    site.page("console", "/risky", "Risky", body)
}

/// A shell of its own with links after `<main>`. `here` is the address of the
/// page, and `late` what the shell has last.
fn tail(here: &str, title: &str, body: View, late: View) -> View {
    let title = title.to_owned();
    let links: Vec<View> = [("tail-a", "/tail"), ("tail-b", "/tail-next")]
        .iter()
        .map(|(id, to)| {
            let link = el("a").attr("id", *id).attr("href", *to);
            let link = if *to == here {
                link.attr("aria-current", "page")
            } else {
                link
            };
            View::from(link.child("link"))
        })
        .collect();
    view! {
        <html lang="en">
            <head><meta charset="utf-8"/><title>{title}</title></head>
            <body>
                <main data-weave-shell="tail">{body}</main>
                <footer>{links}{late}</footer>
            </body>
        </html>
    }
}

/// A link to `/tail-next` with a query of its own, so that only its copy in the
/// other page has the same address.
fn tail_menu(current: bool) -> View {
    let link = el("a").attr("id", "tail-c").attr("href", "/tail-next?menu");
    let link = if current {
        link.attr("aria-current", "page")
    } else {
        link
    };
    View::from(link.child("menu"))
}

fn tail_next(gates: &Gates) -> View {
    let one = gates.content(&gates.one, view! { <p id="one">"one"</p> });
    let body = view! {
        <h1>"Next"</h1>
        <Suspense fallback=view! { <p id="wait-one">"wait one"</p> } content={one}/>
    };
    let menu = gates.content(&gates.two, tail_menu(true));
    let late = view! { <Suspense fallback="…" content={menu}/> };
    tail("/tail-next", "Next", body, late)
}

fn app(site: &Site, gates: &Gates) -> App {
    let security = if site.open_policy {
        Security::new()
    } else {
        Security::new().csp(Csp::new().strict_style_attributes())
    };
    let (first, second, third, fourth) = (site.clone(), site.clone(), site.clone(), site.clone());
    let (slow_gates, risky_gates) = (gates.clone(), gates.clone());
    let next_gates = gates.clone();
    let app = App::new()
        .package("events")
        .with_islands()
        .package_dir(pkg_dir())
        .security(security)
        .route("/", move |_: PageRequest| {
            let view = home(&first);
            async move { view }
        })
        .route("/slow", move |_: PageRequest| {
            let view = slow(&second, &slow_gates);
            async move { view }
        })
        .route("/risky", move |_: PageRequest| {
            let view = risky(&third, &risky_gates);
            async move { view }
        })
        .route("/tail", |_: PageRequest| async {
            tail("/tail", "Tail", view! { <h1>"Tail"</h1> }, tail_menu(false))
        })
        .route("/tail-next", move |_: PageRequest| {
            let view = tail_next(&next_gates);
            async move { view }
        })
        .action("/slow", move |_: PageRequest| {
            let body = view! { <h1 id="sent">"Sent"</h1> };
            let view = fourth.page("console", "/slow", "Sent", body);
            async move { PageResult::from(view) }
        });
    match site.base {
        Base::Root => app,
        Base::Stripped => app.base_path("/team"),
        Base::Nested => app.base_path_nested("/team"),
    }
}

/// Sends the answer of `/tail-next` in two pieces: up to its `<footer>`, and
/// the rest when the gate is open.
async fn split(gates: Gates, mut request: Request, next: Next) -> Response {
    // Compressed bytes could not be cut at a tag.
    request.headers_mut().remove(header::ACCEPT_ENCODING);
    let (parts, body) = next.run(request).await.into_parts();
    let data = body.into_data_stream().flat_map(move |chunk| {
        let chunk = chunk.expect("a piece of the page");
        let footer = b"<footer>";
        let at = chunk.windows(footer.len()).position(|at| at == footer);
        let Some(at) = at.map(|at| at + footer.len()) else {
            return stream::once(std::future::ready(chunk)).left_stream();
        };
        let (first, rest) = (chunk.slice(..at), chunk.slice(at..));
        let mut open = gates.footer.subscribe();
        let rest = async move {
            let _ = open.wait_for(|open| *open).await;
            rest
        };
        stream::once(std::future::ready(first))
            .chain(stream::once(rest))
            .right_stream()
    });
    Response::from_parts(parts, Body::from_stream(data.map(Ok::<_, io::Error>)))
}

/// Ends the body of `/slow` with an error when the test says so.
async fn cut(State(gates): State<Gates>, request: Request, next: Next) -> Response {
    if request.uri().path().ends_with("/tail-next") {
        return split(gates, request, next).await;
    }
    let slow = request.uri().path().ends_with("/slow");
    let response = next.run(request).await;
    if !slow {
        return response;
    }
    let mut cut = gates.cut.subscribe();
    let (parts, body) = response.into_parts();
    let broken = async move {
        let _ = cut.wait_for(|cut| *cut).await;
    };
    let data = body
        .into_data_stream()
        .map(|chunk| chunk.map_err(io::Error::other));
    let error = stream::once(async { Err::<axum::body::Bytes, _>(io::Error::other("cut")) });
    // After a cut the body fails, and else it ends as it is.
    let end = gates.cut.subscribe();
    let tail = error.take_while(move |_| std::future::ready(*end.borrow()));
    let body = Body::from_stream(data.take_until(Box::pin(broken)).chain(tail));
    Response::from_parts(parts, body)
}

struct Run {
    server: TestServer,
    page: Page,
    page_hub: Hub,
    site: Site,
    gates: Gates,
}

impl Run {
    fn url(&self, path: &str) -> String {
        self.server.url(&self.site.url(path))
    }
}

/// The browser on `/`. `before` is a script that runs before the page.
async fn open_with(site: Site, before: Option<&str>) -> Run {
    let gates = Gates::new();
    let (hub, page_hub) = (Hub::new(), Hub::new());
    let app = app(&site, &gates).merge(feeds(&hub, &page_hub));
    // The browser asks for the icon of the site, not of the app.
    let icon = || axum::routing::get(|| async { axum::http::StatusCode::NO_CONTENT });
    let router: Router = match site.base {
        Base::Root => app.into_router(),
        Base::Nested => app.into_router().route("/favicon.ico", icon()),
        Base::Stripped => Router::new()
            .nest("/team", app.into_router())
            .route("/favicon.ico", icon()),
    };
    let router = router.layer(from_fn_with_state(gates.clone(), cut));
    let server = TestServer::start(router).await;
    let page = Page::open().await;
    if let Some(before) = before {
        page.run_before_load(before).await;
    }
    page.goto(&server.url(&site.url("/"))).await;
    if !site.quiet {
        opened(&hub).await;
        ready(&page).await;
    }
    Run {
        server,
        page,
        page_hub,
        site,
        gates,
    }
}

/// Sends a first line. Firefox says that a stream is open only when some of it
/// is there.
async fn opened(hub: &Hub) {
    hub.nth(0).await.send(": open\n\n");
}

async fn open() -> Run {
    open_with(site(Base::Root), None).await
}

async fn address_is(page: &Page, run: &Run, path: &str) {
    page.wait_for(
        &format!("the address {path}"),
        &format!("location.href === '{}'", run.url(path)),
    )
    .await;
}

async fn there(page: &Page, what: &str, selector: &str) {
    page.wait_for(what, &format!("!!document.querySelector('{selector}')"))
        .await;
}

/// The click swapped the region, and both boundaries show their fallbacks.
async fn fallbacks(page: &Page, title: &str) {
    heading(page, title).await;
    page.expect(
        "both fallbacks",
        "!!document.querySelector('main #wait-one') && !!document.querySelector('main #wait-two') \
         && !document.getElementById('one') && !document.getElementById('two')",
    )
    .await;
}

async fn both_parts(page: &Page) {
    page.wait_for(
        "both parts",
        "!!document.querySelector('main #one') && !!document.querySelector('main #two') \
         && !document.querySelector('[data-weave-id], weave-part, #wait-one, #wait-two')",
    )
    .await;
}

async fn fallbacks_then_parts(base: Base) {
    let run = open_with(site(base), None).await;
    let page = &run.page;
    let documents_before = documents(page);
    page.mark_window().await;
    page.eval(WATCH).await;
    follow(page, "to-slow").await;
    fallbacks(page, "Slow").await;
    address_is(page, &run, "/slow").await;
    page.expect(
        "the region is in place",
        "!document.querySelector('main').hasAttribute('aria-busy') \
         && document.querySelectorAll('weave-suspense[aria-busy]').length === 2 \
         && swaps.length === 2",
    )
    .await;

    // The second part comes first, as on a page that streams.
    run.gates.two.send_replace(true);
    there(page, "the second part", "main #two").await;
    page.expect(
        "the first boundary still waits",
        "!!document.querySelector('main #wait-one') && !document.getElementById('wait-two') \
         && swaps.length === 4 && swaps[2][0] === 'weave:before-swap' \
         && swaps[3][0] === 'weave:after-swap'",
    )
    .await;

    run.gates.one.send_replace(true);
    both_parts(page).await;
    page.wait_for(
        "the style of the component in the part",
        "getComputedStyle(document.getElementById('one')).color === 'rgb(20, 0, 0)'",
    )
    .await;
    opened(&run.page_hub).await;
    page.wait_for(
        "the island of the part",
        "document.querySelector('#status #text')?.textContent === 'Open'",
    )
    .await;
    island_ready(page, "lab").await;
    same_document(page).await;
    page.ensure(documents(page) == documents_before, "no new page load")
        .await;
    clean(page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_click_shows_both_fallbacks_at_once_and_then_each_part() {
    fallbacks_then_parts(Base::Root).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_parts_arrive_under_a_base_path() {
    fallbacks_then_parts(Base::Stripped).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_parts_arrive_under_a_nested_base_path() {
    fallbacks_then_parts(Base::Nested).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_late_part_brings_the_first_island_of_the_page() {
    let mut quiet = site(Base::Root);
    quiet.quiet = true;
    let run = open_with(quiet, None).await;
    let page = &run.page;
    page.mark_window().await;
    follow(page, "to-slow").await;
    fallbacks(page, "Slow").await;
    page.ensure(run.page_hub.count() == 0, "no island yet")
        .await;
    run.gates.open();
    both_parts(page).await;
    opened(&run.page_hub).await;
    page.wait_for(
        "the island of the part",
        "document.querySelector('#status #text')?.textContent === 'Open'",
    )
    .await;
    same_document(page).await;
    clean(page, &[]).await;
}

/// The page was seen complete and scrolled, and Back asks for it again while
/// its parts wait.
async fn back_to_a_scrolled_page() -> Run {
    let run = open().await;
    run.gates.open();
    let page = &run.page;
    page.mark_window().await;
    follow(page, "to-slow").await;
    heading(page, "Slow").await;
    both_parts(page).await;
    scroll_to(page, 100, 3000).await;
    follow(page, "home").await;
    heading(page, "Home").await;
    run.gates.close();
    page.eval("history.back()").await;
    fallbacks(page, "Slow").await;
    run
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn back_to_a_page_with_late_parts_ends_at_the_saved_position() {
    let run = back_to_a_scrolled_page().await;
    let page = &run.page;
    page.expect(
        "the region is too short for the position",
        "document.getElementById('scroller').scrollTop < 3000",
    )
    .await;
    run.gates.one.send_replace(true);
    there(page, "the first part", "main #one").await;
    run.gates.two.send_replace(true);
    both_parts(page).await;
    positions(page, 100, 3000).await;
    same_document(page).await;
    clean(page, &[]).await;
}

/// The user scrolled after Back: the parts leave the position alone.
async fn a_user_who_scrolled_stays(run: Run) {
    let page = &run.page;
    scroll_to(page, 50, 0).await;
    run.gates.open();
    both_parts(page).await;
    settle(page).await;
    positions(page, 50, 0).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn after_a_key_the_saved_position_is_not_set_again() {
    let run = back_to_a_scrolled_page().await;
    run.page.press("a").await;
    a_user_who_scrolled_stays(run).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn after_the_pointer_the_saved_position_is_not_set_again() {
    let run = back_to_a_scrolled_page().await;
    run.page.click("main h1").await;
    a_user_who_scrolled_stays(run).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn after_the_wheel_the_saved_position_is_not_set_again() {
    let run = back_to_a_scrolled_page().await;
    // The harness has no wheel of a mouse. The script only listens.
    run.page
        .eval("document.body.dispatchEvent(new WheelEvent('wheel', { bubbles: true }))")
        .await;
    a_user_who_scrolled_stays(run).await;
}

/// The links of the shell that the first piece of an answer does not have get
/// their `aria-current` when the rest is there, also one that a late part of
/// the shell brings.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_link_of_the_shell_after_the_region_gets_the_current_of_the_answer() {
    let mut quiet = site(Base::Root);
    quiet.quiet = true;
    let run = open_with(quiet, None).await;
    let page = &run.page;
    page.goto(&run.url("/tail")).await;
    page.mark_window().await;
    follow(page, "tail-b").await;
    heading(page, "Next").await;
    run.gates.footer.send_replace(true);
    run.gates.open();
    there(page, "the part", "main #one").await;
    page.wait_for(
        "the current link",
        "document.getElementById('tail-b').getAttribute('aria-current') === 'page' \
         && !document.getElementById('tail-a').hasAttribute('aria-current') \
         && document.getElementById('tail-c').getAttribute('aria-current') === 'page'",
    )
    .await;
    same_document(page).await;
    clean(page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_click_during_the_late_parts_aborts_them_and_the_server_drops_the_futures() {
    let run = open().await;
    let page = &run.page;
    page.mark_window().await;
    follow(page, "to-slow").await;
    fallbacks(page, "Slow").await;
    follow(page, "home").await;
    run.gates.wait_for_dropped(2).await;
    heading(page, "Home").await;
    address_is(page, &run, "/").await;
    run.gates.open();
    settle(page).await;
    page.expect("nothing of the old page", "!document.getElementById('one')")
        .await;
    same_document(page).await;
    clean(page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn back_during_the_late_parts_aborts_them() {
    let run = open().await;
    let page = &run.page;
    page.mark_window().await;
    follow(page, "to-slow").await;
    fallbacks(page, "Slow").await;
    page.eval("history.back()").await;
    run.gates.wait_for_dropped(2).await;
    heading(page, "Home").await;
    same_document(page).await;
    clean(page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_fragment_and_back_inside_the_page_leave_the_late_parts() {
    let run = open().await;
    let page = &run.page;
    page.mark_window().await;
    follow(page, "to-slow").await;
    fallbacks(page, "Slow").await;
    follow(page, "hash").await;
    address_is(page, &run, "/slow#wait-one").await;
    page.eval("history.back()").await;
    address_is(page, &run, "/slow").await;
    settle(page).await;
    run.gates.open();
    both_parts(page).await;
    page.ensure(*run.gates.dropped.borrow() == 0, "no future was dropped")
        .await;
    same_document(page).await;
    clean(page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_form_sent_during_the_late_parts_leaves_no_old_part_in_its_answer() {
    let run = open().await;
    let page = &run.page;
    page.mark_window().await;
    follow(page, "to-slow").await;
    fallbacks(page, "Slow").await;
    follow(page, "send").await;
    heading(page, "Sent").await;
    run.gates.open();
    settle(page).await;
    page.expect(
        "only the answer",
        "!document.getElementById('one') && !document.getElementById('two')",
    )
    .await;
    same_document(page).await;
    clean(page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_fragment_in_a_late_part_is_scrolled_to_when_it_comes() {
    let run = open().await;
    let page = &run.page;
    page.mark_window().await;
    follow(page, "to-anchor").await;
    fallbacks(page, "Slow").await;
    run.gates.open();
    both_parts(page).await;
    page.wait_for(
        "the element at the top",
        "Math.abs(document.getElementById('late-end').getBoundingClientRect().top \
         - Math.max(0, document.getElementById('scroller').getBoundingClientRect().top)) < 40",
    )
    .await;
    address_is(page, &run, "/slow#late-end").await;
    same_document(page).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_broken_connection_leaves_the_fallbacks() {
    let run = open().await;
    let page = &run.page;
    let documents_before = documents(page);
    page.mark_window().await;
    follow(page, "to-slow").await;
    fallbacks(page, "Slow").await;
    run.gates.cut.send_replace(true);
    run.gates.wait_for_dropped(2).await;
    settle(page).await;
    fallbacks(page, "Slow").await;
    address_is(page, &run, "/slow").await;
    same_document(page).await;
    page.ensure(documents(page) == documents_before, "no new page load")
        .await;
}

/// The policy of the other tests would block these too, so this app has none.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn nothing_of_a_late_part_runs_or_loads() {
    let mut open_site = site(Base::Root);
    open_site.open_policy = true;
    let run = open_with(open_site, None).await;
    let page = &run.page;
    page.mark_window().await;
    follow(page, "to-risky").await;
    heading(page, "Risky").await;
    there(page, "the fallback", "main #wait-one").await;
    run.gates.open();
    there(page, "the part", "main #one").await;
    settle(page).await;
    page.expect(
        "only the data is there",
        "window.ran === undefined && document.querySelectorAll('main script').length === 1 \
         && document.getElementById('data').textContent.includes('<noscript>')",
    )
    .await;
    let pixel = run.url("/late-pixel");
    page.ensure(
        page.requests().iter().all(|request| request.url != pixel),
        "no image of a `<noscript>`",
    )
    .await;
    same_document(page).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_browser_that_cannot_read_a_body_in_pieces_waits_for_all_of_it() {
    let run = open_with(
        site(Base::Root),
        Some("Object.defineProperty(Response.prototype, 'body', { get: () => undefined })"),
    )
    .await;
    let page = &run.page;
    page.mark_window().await;
    page.expect("no body", "new Response('x').body === undefined")
        .await;
    follow(page, "to-slow").await;
    page.wait_for_requests("/slow", 1).await;
    settle(page).await;
    page.expect(
        "the old page is still there",
        "document.querySelector('main h1').textContent === 'Home'",
    )
    .await;
    run.gates.open();
    heading(page, "Slow").await;
    both_parts(page).await;
    same_document(page).await;
    clean(page, &[]).await;
}
