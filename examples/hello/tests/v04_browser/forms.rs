//! Form actions on pages that contain or can introduce an island.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use hello::islands::v04_lab::{HydrateLab, HydrateLabProps};
use weave::{App, Cookie, PageRequest, PageResult, View, view};
use weave_browser_test::{Page, TestServer};

use super::{hello_pkg_dir, wait_hydrated};

fn mixed_page(message: &'static str) -> View {
    view! {
        <html><head><title>"Edit"</title></head><body>
            <main>
                <form method="post">
                    <button type="submit" name="choice" value="invalid" id="invalid">"Validate"</button>
                    <button type="submit" name="choice" value="save" id="save">"Save"</button>
                </form>
                <p id="notice">{message}</p>
                <HydrateLab/>
            </main>
        </body></html>
    }
}

async fn submit(request: PageRequest) -> PageResult {
    if request.form("choice") == Some("save") {
        PageResult::Redirect("/edit".to_owned()).cookie(Cookie::new("flash", "saved").not_secure())
    } else {
        PageResult::from(mixed_page("invalid")).status(422)
    }
}

async fn check_counter(page: &Page) {
    wait_hydrated(page).await;
    page.click("#hydrate-bump").await;
    page.wait_for(
        "one click updates the current island once",
        "document.getElementById('hydrate-bump')?.textContent === 'Count: 1'",
    )
    .await;
}

fn plain_page(message: &'static str) -> View {
    view! {
        <html><head><title>"Start"</title></head><body>
            <main>
                <form method="post">
                    <button id="preview" name="choice" value="preview">"Preview"</button>
                </form>
                <form method="post" data-weave-reload="true">
                    <button id="edit" name="choice" value="edit">"Edit"</button>
                </form>
                <p id="notice">{message}</p>
            </main>
        </body></html>
    }
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn one_form_can_navigate_to_an_island_while_another_updates_in_place() {
    let app = App::new()
        .package("hello")
        .package_dir(hello_pkg_dir())
        .base_path_nested("/team")
        .route("/start", |_| async { plain_page("ready") })
        .action("/start", |request| async move {
            match request.form("choice") {
                Some("preview") => PageResult::from(plain_page("preview")),
                Some("edit") => PageResult::from(mixed_page("invalid")).status(422),
                _ => PageResult::from(plain_page("missing choice")).status(400),
            }
        });
    let server = TestServer::start(app.into_router()).await;
    let page = Page::open().await;
    page.goto(&server.url("/team/start")).await;
    page.mark_window().await;
    page.click("#preview").await;
    page.wait_for(
        "the plain form updated in place",
        "document.getElementById('notice')?.textContent === 'preview'",
    )
    .await;
    assert!(page.window_is_marked().await);

    // The script is active in this document. Only the marked form bypasses it.
    page.click("#edit").await;
    check_counter(&page).await;
    assert!(!page.window_is_marked().await);
    assert_eq!(page.status(), Some(422));
    let posts = page.posts();
    assert_eq!(posts.len(), 2);
    assert!(matches!(posts[0].kind.as_str(), "Fetch" | "XHR"));
    assert_eq!(posts[1].kind, "Document");
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn an_island_stays_interactive_after_validation_and_redirects() {
    check_submissions(true).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn disabling_enhancement_keeps_navigation_and_consumes_each_flash_once() {
    check_submissions(false).await;
}

async fn check_submissions(enhance: bool) {
    let gets = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&gets);
    let app = App::new()
        .package("hello")
        .package_dir(hello_pkg_dir())
        .base_path_nested("/team")
        .enhance_forms(enhance)
        .route("/edit", move |request| {
            counter.fetch_add(1, Ordering::SeqCst);
            async move {
                if request.cookie("flash").as_deref() == Some("saved") {
                    PageResult::from(mixed_page("saved"))
                        .cookie(Cookie::remove("flash").not_secure())
                } else {
                    PageResult::from(mixed_page("ready"))
                }
            }
        })
        .action("/edit", submit);
    let server = TestServer::start(app.into_router()).await;
    let page = Page::open().await;
    page.goto(&server.url("/team/edit")).await;
    check_counter(&page).await;

    // Only the successful POSTs may trigger a GET of the edit page.
    for (button, notice, status, posts, reads) in [
        ("#invalid", "invalid", 422, 1, 1),
        ("#save", "saved", 200, 2, 2),
        ("#invalid", "invalid", 422, 3, 2),
        ("#save", "saved", 200, 4, 3),
    ] {
        page.mark_window().await;
        page.click(button).await;
        page.wait_for(
            "the server's response",
            &format!("document.getElementById('notice')?.textContent === '{notice}'"),
        )
        .await;
        let requests = page.posts();
        assert_eq!(requests.len(), posts);
        let kind = requests.last().unwrap().kind.as_str();
        if enhance {
            assert!(page.window_is_marked().await);
            assert!(matches!(kind, "Fetch" | "XHR"));
            // A validation response changes the region, not the document status.
            assert_eq!(page.status(), Some(200));
        } else {
            assert!(!page.window_is_marked().await);
            assert_eq!(kind, "Document");
            assert_eq!(page.status(), Some(status));
        }
        check_counter(&page).await;
        assert_eq!(page.posts().len(), posts);
        assert_eq!(gets.load(Ordering::SeqCst), reads);
    }
    // The successful redirect consumed the one-time notice, with no replay.
    page.reload().await;
    page.expect(
        "no second flash",
        "document.getElementById('notice').textContent === 'ready'",
    )
    .await;
    assert_eq!(page.posts().len(), 4);
}
