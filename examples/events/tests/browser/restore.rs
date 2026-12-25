//! Forward to a page that Back left with a page load (ADR 0011 and ADR 0031).
//! Firefox keeps such a page and shows it again.

use std::sync::atomic::Ordering;

use super::links::{Run, address, go, heading, loaded_again, open};
use super::state;

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn forward_after_back_without_a_frame_loads_the_page_of_the_entry() {
    let run = open("/doc").await;
    let page = &run.page;
    // Firefox keeps only a page without an open stream.
    page.click("#close").await;
    state(page, "Closed").await;
    go(page, "/form").await;
    heading(page, "Form").await;
    // Without a frame, Back loads the page as a whole.
    page.eval("document.querySelector('main').removeAttribute('data-weave-frame')")
        .await;
    page.mark_window().await;

    page.eval("history.back()").await;
    loaded_again(page).await;
    heading(page, "Doc").await;
    address(page, &run, "/doc").await;
    page.eval("history.forward()").await;

    address(page, &run, "/form").await;
    page.wait_for(
        "the page of the entry, not the one that was left",
        "document.querySelector('main h1')?.textContent === 'Form' \
         && document.querySelector('main').hasAttribute('data-weave-frame')",
    )
    .await;
}

/// The page of the form, swapped in, without an open stream, so that a browser
/// can keep it. `handler` is added to it.
async fn form_with_a_handler(handler: &str) -> Run {
    let run = open("/doc").await;
    let page = &run.page;
    page.click("#close").await;
    state(page, "Closed").await;
    go(page, "/form").await;
    heading(page, "Form").await;
    page.eval(&format!(
        "window.asked = 0; addEventListener('beforeunload', {handler})"
    ))
    .await;
    run
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_page_where_the_user_stayed_is_kept_as_it_is_later() {
    let run =
        form_with_a_handler("e => { if (e.isTrusted) window.asked++; else e.preventDefault() }")
            .await;
    let page = &run.page;
    run.site.switches.stay.store(true, Ordering::SeqCst);
    page.eval("history.back()").await;
    page.wait_for("the browser asks", "window.asked === 1")
        .await;
    address(page, &run, "/form").await;

    // The user leaves with a link, and comes back.
    run.site.switches.stay.store(false, Ordering::SeqCst);
    page.mark_window().await;
    page.click("#to-doc").await;
    loaded_again(page).await;
    heading(page, "Doc").await;
    page.eval("history.back()").await;
    address(page, &run, "/form").await;
    heading(page, "Form").await;
    page.expect("the page that was kept", "window.asked === 2")
        .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_page_left_because_the_browser_did_not_ask_is_not_shown_for_another_entry() {
    // The handler objects to the question of the script alone.
    let run = form_with_a_handler("e => { if (!e.isTrusted) e.preventDefault() }").await;
    let page = &run.page;
    page.mark_window().await;
    page.eval("history.back()").await;
    loaded_again(page).await;
    heading(page, "Doc").await;

    page.eval("history.back()").await;
    address(page, &run, "/doc").await;
    heading(page, "Doc").await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_second_back_without_a_frame_goes_to_the_entry_before() {
    let run = open("/reports").await;
    let page = &run.page;
    go(page, "/doc").await;
    heading(page, "Doc").await;
    go(page, "/form").await;
    heading(page, "Form").await;
    page.eval("document.querySelector('main').removeAttribute('data-weave-frame')")
        .await;
    page.mark_window().await;
    page.eval("history.back()").await;
    loaded_again(page).await;
    heading(page, "Doc").await;
    address(page, &run, "/doc").await;
    page.eval("history.back()").await;
    address(page, &run, "/reports").await;
    heading(page, "Reports").await;
}
