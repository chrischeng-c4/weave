//! Forward to a page that Back left with a page load (ADR 0011 and ADR 0031).
//! Firefox keeps such a page and shows it again.

use super::links::{address, go, heading, loaded_again, open};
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
