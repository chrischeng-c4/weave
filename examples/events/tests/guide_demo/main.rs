//! The demo pages of `examples/guide`, in a headless Chromium.

#[path = "../common/pkg.rs"]
mod pkg;
mod session;

use weave_browser_test::{Page, TestServer};

#[tokio::test]
#[ignore = "needs Chromium"]
async fn the_guide_shows_the_progress_of_a_job() {
    let app = guide::app()
        .package_dir(pkg::build("guide"))
        .security(guide::security::security())
        .merge(guide::progress::routes());
    let server = TestServer::start(app.into_router()).await;
    let page = Page::open().await;
    page.goto(&server.url("/progress")).await;
    let done = "document.getElementById('job-status')?.textContent === 'Done' \
                && document.getElementById('job-bar')?.value === 5";
    page.wait_for("the end of the job", done).await;
    page.click("#job-again").await;
    page.wait_for(
        "the job starts again",
        "document.getElementById('job-status')?.textContent !== 'Done'",
    )
    .await;
    page.wait_for("the end of the second job", done).await;
    page.ensure(page.violations().is_empty(), "no violation")
        .await;
}
