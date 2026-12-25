//! The page `/account` of `examples/guide`, in a headless Chromium: sign in,
//! sign out and the back button. It needs no browser package.

use weave::{Sessions, SigningKey};
use weave_browser_test::{Page, TestServer};

const NAME: &str = "input[name=user]";
const SIGN_IN: &str = "#sign-in";
const SIGN_OUT: &str = "#sign-out";
const SIGNED_IN: &str = "document.querySelector('#who')?.textContent === 'Signed in as ada'";
const SIGNED_OUT: &str = "document.readyState === 'complete' \
     && !!document.querySelector('#sign-in') && !document.querySelector('#who')";

async fn start() -> (TestServer, Page) {
    let app = guide::app()
        .security(guide::security::security())
        .sessions(Sessions::new(SigningKey::random()));
    let server = TestServer::start(app.into_router()).await;
    (server, Page::open().await)
}

/// Sign in, reload, sign out, then go back to a page that showed the session.
async fn sign_in_and_out(server: &TestServer, page: &Page) {
    page.goto(&server.url("/account")).await;
    page.wait_for("the form", SIGNED_OUT).await;
    page.type_into(NAME, "ada").await;
    page.click(SIGN_IN).await;
    page.wait_for("the session", SIGNED_IN).await;
    page.reload().await;
    page.expect("the session after a reload", SIGNED_IN).await;

    // A second entry in the history that shows the session.
    page.click("#again").await;
    page.wait_for(
        "the second page",
        &format!("location.search === '?again=1' && {SIGNED_IN}"),
    )
    .await;
    page.click(SIGN_OUT).await;
    page.wait_for("signed out", SIGNED_OUT).await;

    for address in ["/account?again=1", "/account"] {
        page.eval("history.back()").await;
        page.wait_for(
            "no session after back",
            &format!("location.pathname + location.search === '{address}' && {SIGNED_OUT}"),
        )
        .await;
    }
    page.ensure(page.violations().is_empty(), "no violation")
        .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_session_ends_also_for_the_back_button() {
    let (server, page) = start().await;
    sign_in_and_out(&server, &page).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_session_works_without_javascript() {
    let (server, page) = start().await;
    page.disable_javascript().await;
    sign_in_and_out(&server, &page).await;
}
