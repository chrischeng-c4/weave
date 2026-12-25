//! Parts of the acceptance criteria of soft navigation that need more than one
//! step: rows of decision 21, the keyboard and the base paths.

use std::sync::atomic::Ordering;

use weave_browser_test::{Page, PostRule};

use super::firefox;
use super::links::{
    Base, Run, address, fetches, go, heading, loaded_again, not_found, open, open_at,
    same_document, settle,
};
use super::the_load_ended_the_post;

/// Makes a link in the region and clicks it, after `set` has run on it as `a`.
fn a_link(href: &str, set: &str) -> String {
    format!(
        "(()=>{{const a=document.createElement('a');a.href='{href}';{set};\
         document.querySelector('main').append(a);a.click()}})()"
    )
}

/// The browser on `/form`, with a post on its way.
async fn posted(base: Base) -> Run {
    let run = open_at(base, "/form").await;
    run.page
        .eval("document.querySelector('main form').requestSubmit(document.getElementById('wait'))")
        .await;
    run.page.wait_for_posts(1).await;
    run
}

/// After `script`, the answer to the post is shown.
async fn the_answer_is_shown_after(script: &str) {
    let run = posted(Base::Root).await;
    run.page.eval(script).await;
    settle(&run.page).await;
    run.site.switches.send.notify_one();
    heading(&run.page, "Late answer").await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_click_on_a_place_in_the_page_keeps_the_answer() {
    the_answer_is_shown_after("document.getElementById('hash').click()").await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_download_keeps_the_answer() {
    the_answer_is_shown_after(&a_link("/notes", "a.download='n.txt'")).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_link_to_another_tab_keeps_the_answer() {
    the_answer_is_shown_after(&a_link("/nothing", "a.target='_blank'")).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_link_for_the_top_window_keeps_the_answer() {
    let script = a_link("/nothing", "a.target='_top'");
    if !firefox() {
        return the_answer_is_shown_after(&script).await;
    }
    let run = posted(Base::Root).await;
    run.page.eval(&script).await;
    the_load_ended_the_post(&run.page).await;
    run.site.switches.send.notify_one();
    settle(&run.page).await;
    heading(&run.page, "Form").await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_link_for_the_tab_of_the_base_keeps_the_answer() {
    let base =
        "document.head.append(Object.assign(document.createElement('base'),{target:'_blank'}))";
    the_answer_is_shown_after(&format!("{base};{}", a_link("/nothing", "0"))).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_link_outside_of_the_base_path_drops_the_answer() {
    let run = posted(Base::Stripped).await;
    // The answer to this address is 204, so the browser stays.
    run.page.eval(&a_link("/favicon.ico", "0")).await;
    // Chromium also asks for the icon of the page by itself. Firefox does not
    // in a test. In Firefox the load ends the post too (ADR 0029).
    let requests = if firefox() { 1 } else { 2 };
    run.page.wait_for_requests("/favicon.ico", requests).await;
    if firefox() {
        the_load_ended_the_post(&run.page).await;
    }
    run.site.switches.send.notify_one();
    settle(&run.page).await;
    heading(&run.page, "Form").await;
}

/// The answer to a post is shown after a click that waited and was aborted by
/// Back inside the region.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_click_that_back_aborts_inside_the_region_keeps_the_answer() {
    let run = open("/form").await;
    let page = &run.page;
    page.click("#hash").await;
    address(page, &run, "/form#end").await;
    page.click("#wait").await;
    page.wait_for_posts(1).await;
    page.on_path("/reports", PostRule::Hold);
    page.click("#away").await;
    page.wait_for_requests("/reports", 1).await;
    page.eval("history.back()").await;
    address(page, &run, "/form").await;
    run.site.switches.send.notify_one();
    heading(page, "Late answer").await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_link_to_another_tab_leaves_a_click_that_waits() {
    let run = open("/").await;
    let page = &run.page;
    page.on_path("/reports", PostRule::Hold);
    page.eval("document.getElementById('to-reports').click()")
        .await;
    page.wait_for_requests("/reports", 1).await;
    page.eval(&a_link("/nothing", "a.target='_blank'")).await;
    settle(page).await;
    page.release_requests();
    heading(page, "Reports").await;
}

/// Back waits for `/doc`, and then the link `href` is clicked.
async fn a_link_while_back_waits(href: &str, set: &str) -> Run {
    let run = open("/doc").await;
    let page = &run.page;
    page.mark_window().await;
    go(page, "/reports").await;
    heading(page, "Reports").await;
    page.on_path("/doc", PostRule::Hold);
    page.eval("history.back()").await;
    page.wait_for_requests("/doc", 2).await;
    page.eval(&a_link(href, set)).await;
    run
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_place_in_the_page_ends_a_back_that_waits_first() {
    let run = a_link_while_back_waits("#end", "0").await;
    address(&run.page, &run, "/reports#end").await;
    heading(&run.page, "Reports").await;
    same_document(&run.page).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_link_of_the_browser_ends_a_back_that_waits_first() {
    let run = a_link_while_back_waits("/nothing", "a.dataset.weaveReload=''").await;
    run.page.wait_for_requests("/nothing", 1).await;
    address(&run.page, &run, "/reports").await;
    heading(&run.page, "Reports").await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn back_and_forward_to_a_marked_entry_of_the_region_load_nothing() {
    let run = open("/doc").await;
    let page = &run.page;
    page.mark_window().await;
    // As an island that keeps the mark writes its query.
    page.eval(
        "history.pushState(history.state, '', '?tab=2'); history.pushState(history.state, '', '?tab=3')",
    )
    .await;
    page.eval("history.back()").await;
    address(page, &run, "/doc?tab=2").await;
    page.eval("history.forward()").await;
    address(page, &run, "/doc?tab=3").await;
    settle(page).await;
    page.ensure(
        fetches(page, &run.url("/doc?tab=2")) == 0 && fetches(page, &run.url("/doc?tab=3")) == 0,
        "no request",
    )
    .await;
    same_document(page).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn by_keyboard_the_focus_goes_to_the_place_of_the_fragment() {
    let run = open("/").await;
    let page = &run.page;
    page.mark_window().await;
    page.eval("document.getElementById('there').focus()").await;
    page.press("Enter").await;
    heading(page, "Reports").await;
    page.wait_for("the focus", "document.activeElement?.id === 'end'")
        .await;
    same_document(page).await;
}

async fn login(page: &Page) {
    page.wait_for(
        "the login page",
        "document.querySelector('h1')?.textContent === 'Login'",
    )
    .await;
}

/// The harder cases below a path: a newer click, a post that is left, a login
/// page, a fragment of another region and a deleted page.
async fn a_rough_tour(base: Base) {
    let run = open_at(base, "/doc").await;
    let page = &run.page;
    let url = |path: &str| run.site.url(path);
    // A newer click wins.
    page.on_path(&url("/reports"), PostRule::Hold);
    page.eval("document.getElementById('to-reports').click()")
        .await;
    page.wait_for_requests(&url("/reports"), 1).await;
    go(page, &url("/form")).await;
    heading(page, "Form").await;
    page.release_requests();
    // The answer to a post is not shown after a click.
    page.eval("document.querySelector('main form').requestSubmit(document.getElementById('wait'))")
        .await;
    page.wait_for_posts(1).await;
    page.click("#away").await;
    heading(page, "Reports").await;
    run.site.switches.send.notify_one();
    settle(page).await;
    heading(page, "Reports").await;
    // A post with a redirect to another shell loads the page as a whole.
    go(page, &url("/form")).await;
    heading(page, "Form").await;
    page.mark_window().await;
    page.click("#login").await;
    loaded_again(page).await;
    login(page).await;
    // Back inside a fragment of another region loads it, and a deleted page is
    // the 404 page.
    go(page, &url("/doc#end")).await;
    heading(page, "Doc").await;
    page.click("#self").await;
    address(page, &run, "/doc").await;
    page.eval("document.querySelector('main h1').dataset.old = 1; history.back()")
        .await;
    address(page, &run, "/doc#end").await;
    // Until the region is there, a click would end this Back first.
    page.wait_for(
        "the region of the entry",
        "!document.querySelector('h1[data-old]')",
    )
    .await;
    go(page, &url("/reports")).await;
    heading(page, "Reports").await;
    run.site.switches.gone.store(true, Ordering::SeqCst);
    page.eval("history.back()").await;
    not_found(page).await;
    address(page, &run, "/doc#end").await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_harder_cases_under_a_base_path() {
    a_rough_tour(Base::Stripped).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_harder_cases_under_a_nested_base_path() {
    a_rough_tour(Base::Nested).await;
}
