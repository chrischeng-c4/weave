//! `scope_slot` in a headless Chromium (ADR 0028). The slot holds an
//! `event_source`, so the server sees when its scope ends.

use events::islands::slot::{Slot, SlotProps};
use weave::{Csp, PageResult, Security, view};

use super::{Hub, clean, document, island_ready, open, pkg_dir};

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_scope_in_a_slot_ends_at_the_next_enter_at_clear_and_with_the_island() {
    let hub = Hub::new();
    let page_of = || {
        document(view! {
            <form method="post"><button id="send">"Send"</button></form>
            <Slot url="/feed".to_owned()/>
        })
    };
    let app = events::app()
        .package_dir(pkg_dir())
        .security(Security::new().csp(Csp::new()))
        .route("/slot", move |_| async move { page_of() })
        .action("/slot", move |_| async move {
            PageResult::from(page_of()).status(422)
        })
        .merge(hub.router("/feed"));
    let (_server, page) = open(app.into_router(), "/slot").await;
    island_ready(&page, "open").await;

    // A handler runs outside any scope. The slot makes one.
    page.click("#open").await;
    let first = hub.nth(0).await;
    page.click("#open").await;
    first.closed().await;
    let second = hub.nth(1).await;
    page.click("#close").await;
    second.closed().await;

    // The form swap unmounts the island while the slot is open.
    page.click("#open").await;
    let third = hub.nth(2).await;
    assert!(!third.is_closed());
    // A load of another page would close the stream too.
    page.mark_window().await;
    page.click("#send").await;
    third.closed().await;
    assert!(
        page.window_is_marked().await,
        "the form was swapped in place"
    );
    assert_eq!(hub.count(), 3);
    clean(&page, &["status of 422"]).await;
}
