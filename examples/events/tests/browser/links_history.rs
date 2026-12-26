//! Back and Forward between pages that the browser keeps, and while a page is
//! still loading (ADR 0031, decisions 15 and 21).
//!
//! Firefox keeps no page with an open event stream. So most of these tests use
//! pages without one: then the browser keeps each page that is left.

use std::sync::atomic::Ordering;

use weave_browser_test::{Page, PostRule};

use super::firefox;
use super::links::{
    Base, Run, Site, address, documents, follow, go, heading, not_found, open, same_document,
    serve, settle, site,
};

/// The browser on `/`, in a shell without an island.
async fn open_quiet() -> Run {
    let site = Site {
        quiet: true,
        ..site(Base::Root)
    };
    let (server, hub, page_hub) = serve(site.clone(), false).await;
    let page = Page::open().await;
    page.goto(&server.url("/")).await;
    Run {
        server,
        page,
        hub,
        page_hub,
        site,
    }
}

/// `/`, `/doc` and `/auto` are entries of one document. `/doc` is deleted then,
/// and Back shows the 404 page, which has a document of its own.
async fn deleted_in_the_middle() -> Run {
    let run = open_quiet().await;
    let page = &run.page;
    follow(page, "to-doc").await;
    heading(page, "Doc").await;
    go(page, "/auto").await;
    heading(page, "Auto").await;
    run.site.switches.gone.store(true, Ordering::SeqCst);
    page.eval("history.back()").await;
    not_found(page).await;
    address(page, &run, "/doc").await;
    run
}

/// Waits until a new document of `/auto` is loaded. The page before it has the
/// mark of `Page::mark_window`.
async fn auto_is_loaded(page: &Page, run: &Run) {
    page.wait_for(
        "a new document",
        "!window.__weaveMark && document.readyState === 'complete'",
    )
    .await;
    heading(page, "Auto").await;
    address(page, run, "/auto").await;
    settle(page).await;
}

/// Firefox keeps one page for all entries that one document made. So Back to the
/// first entry gives the page that was kept for the last one.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn back_to_the_first_entry_does_not_show_the_page_kept_for_the_last_one() {
    let run = deleted_in_the_middle().await;
    let page = &run.page;
    page.mark_window().await;
    page.eval("history.forward()").await;
    auto_is_loaded(page, &run).await;
    page.eval("history.back()").await;
    not_found(page).await;
    page.eval("history.back()").await;
    heading(page, "Home").await;
    address(page, &run, "/").await;
    // All entries are still there.
    page.eval("history.forward()").await;
    not_found(page).await;
    address(page, &run, "/doc").await;
    page.eval("history.forward()").await;
    heading(page, "Auto").await;
    address(page, &run, "/auto").await;
}

/// The same with one step over two entries, as from the menu of the button.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_step_over_two_entries_shows_the_page_of_its_entry() {
    let run = open_quiet().await;
    let page = &run.page;
    follow(page, "to-doc").await;
    heading(page, "Doc").await;
    page.goto(&run.url("/plain")).await;
    page.eval("history.go(-2)").await;
    heading(page, "Home").await;
    address(page, &run, "/").await;
    page.eval("history.forward()").await;
    heading(page, "Doc").await;
    address(page, &run, "/doc").await;
}

/// Firefox shows the page that Back left, and the script loads it again. The
/// user goes Back before that load has an answer.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn back_while_a_kept_page_loads_again_is_not_lost() {
    let run = deleted_in_the_middle().await;
    let page = &run.page;
    run.site.switches.hold.store(true, Ordering::SeqCst);
    // Chromium answers no `eval` while a page load waits, so the test does not
    // look at the page. Chromium loads the page, and still shows the 404 page.
    page.eval("setTimeout(() => history.forward())").await;
    page.wait_for_requests("/auto", 2).await;
    if firefox() {
        heading(page, "Auto").await;
    }
    page.eval("setTimeout(() => history.back())").await;
    settle(page).await;
    run.site.switches.hold.store(false, Ordering::SeqCst);
    settle(page).await;
    not_found(page).await;
    address(page, &run, "/doc").await;
    page.eval("history.back()").await;
    heading(page, "Home").await;
    address(page, &run, "/").await;
}

/// Goes from `/reports` Back to `/doc`, whose answer does not fit and whose page
/// load gets no answer, and then Forward.
async fn forward_while_back_waits(run: &Run) {
    let page = &run.page;
    run.site.switches.deployed.store(true, Ordering::SeqCst);
    run.site.switches.hang.store(true, Ordering::SeqCst);
    // The page does it with a timer, because Chromium answers no `eval` while
    // the page load waits. The script writes the `?` when it starts that load.
    page.eval(
        "history.back(); const timer = setInterval(() => { \
         if (!location.href.endsWith('?')) return; \
         clearInterval(timer); setTimeout(() => history.forward(), 500) }, 20); 0",
    )
    .await;
    // The click, the request of Back and the page load of it.
    page.wait_for_requests("/doc", 3).await;
}

/// The page load of Back does not take the place of the page that Forward asks
/// for.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn forward_while_the_page_of_back_loads_keeps_the_region_and_back_still_works() {
    let run = open_quiet().await;
    let page = &run.page;
    follow(page, "to-doc").await;
    heading(page, "Doc").await;
    go(page, "/auto").await;
    heading(page, "Auto").await;
    page.mark_window().await;
    page.eval("document.getElementById('auto').value = 'kept'")
        .await;
    let before = documents(page);
    forward_while_back_waits(&run).await;
    address(page, &run, "/auto").await;
    run.site.switches.hang.store(false, Ordering::SeqCst);
    run.site.switches.open.notify_one();
    settle(page).await;
    heading(page, "Auto").await;
    address(page, &run, "/auto").await;
    page.expect(
        "the typed text",
        "document.getElementById('auto').value === 'kept'",
    )
    .await;
    same_document(page).await;
    page.ensure(documents(page) == before + 1, "only the page of Back")
        .await;

    // The entry keeps the `?` of the load that did not end (decision 15).
    page.eval("history.back()").await;
    heading(page, "Doc").await;
    address(page, &run, "/doc?").await;
    page.ensure(!page.window_is_marked().await, "a whole page load")
        .await;
    page.eval("history.back()").await;
    heading(page, "Home").await;
    address(page, &run, "/").await;
}

/// A request of the app that waits, with its result in `window.request`.
async fn request_waits(page: &Page) {
    page.on_path("/notes", PostRule::Hold);
    page.eval(
        "window.request = 'waits'; fetch('/notes').then(() => request = 'answered', \
         () => request = 'ended'); 0",
    )
    .await;
    page.wait_for_requests("/notes", 1).await;
}

/// Back and Forward that swap the region end nothing outside of it.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn back_and_forward_keep_the_stream_and_the_requests_of_the_shell() {
    let run = open("/").await;
    let page = &run.page;
    let shell = run.hub.nth(0).await;
    follow(page, "to-doc").await;
    heading(page, "Doc").await;
    request_waits(page).await;
    page.eval("history.back()").await;
    heading(page, "Home").await;
    page.eval("history.forward()").await;
    heading(page, "Doc").await;
    page.release_requests();
    page.wait_for("the answer", "window.request === 'answered'")
        .await;
    shell.send("data: one\n\n");
    super::log(page, "message id= data=\"one\";").await;
    page.ensure(run.hub.count() == 1, "one connection of the shell")
        .await;
}

/// Firefox ends the streams and the requests of a page when a page load starts,
/// also when the load is dropped later (ADR 0029). Chromium does not, and the
/// script must not end them either.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn forward_while_the_page_of_back_loads_ends_only_what_the_browser_ended() {
    let run = open("/").await;
    let page = &run.page;
    let shell = run.hub.nth(0).await;
    follow(page, "to-doc").await;
    heading(page, "Doc").await;
    go(page, "/auto").await;
    heading(page, "Auto").await;
    page.mark_window().await;
    request_waits(page).await;
    forward_while_back_waits(&run).await;
    address(page, &run, "/auto").await;
    run.site.switches.open.notify_one();
    settle(page).await;
    heading(page, "Auto").await;
    same_document(page).await;
    page.release_requests();
    if firefox() {
        shell.closed().await;
        page.wait_for("the end of the request", "window.request === 'ended'")
            .await;
        // The island works, and can open its stream again.
        page.click("#reopen").await;
        let second = run.hub.nth(1).await;
        second.send("data: two\n\n");
        super::log(page, "message id= data=\"two\";").await;
    } else {
        page.wait_for("the answer", "window.request === 'answered'")
            .await;
        shell.send("data: one\n\n");
        super::log(page, "message id= data=\"one\";").await;
        page.ensure(run.hub.count() == 1, "one connection of the shell")
            .await;
    }
}

/// The script loads a kept page again only when it is the wrong one.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_kept_page_of_its_own_entry_is_not_loaded_again() {
    let run = open_quiet().await;
    let page = &run.page;
    go(page, "/auto").await;
    heading(page, "Auto").await;
    page.mark_window().await;
    page.type_into("#auto", "kept").await;
    page.eval("location.assign('about:blank')").await;
    page.wait_for("the other page", "location.href === 'about:blank'")
        .await;
    page.eval("history.back()").await;
    heading(page, "Auto").await;
    address(page, &run, "/auto").await;
    settle(page).await;
    same_document(page).await;
    page.expect(
        "the typed text",
        "document.getElementById('auto').value === 'kept'",
    )
    .await;
}
