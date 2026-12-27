//! `/cookies`: the session cookie `__Host-session`, `Secure` and
//! `SameSite=Lax`, on `127.0.0.1` and on `localhost`. A browser takes these as
//! two sites.

use axum::Router;
use axum::extract::Query;
use axum::response::Html;
use axum::routing::get;
use serde::Deserialize;
use weave_browser_test::{Page, Received, TestServer};

use crate::common::{self, text};
use crate::{browser, note, serve};

#[derive(Deserialize)]
struct Outside {
    to: String,
}

/// A page of another site: a link and a form post to `to`. It is no part of the
/// app, so it has no policy.
async fn outside(Query(Outside { to }): Query<Outside>) -> Html<String> {
    Html(format!(
        "<!doctype html><link rel=\"icon\" href=\"data:,\"><a id=\"link\" href=\"{to}\">Link</a>\
         <form method=\"post\" action=\"{to}\"><input type=\"hidden\" name=\"sign-out\" \
         value=\"yes\"><button id=\"post\">Post</button></form>"
    ))
}

async fn watched() -> (TestServer, Page) {
    let router: Router = common::app("1", None)
        .into_router()
        .route("/outside", get(outside));
    serve(router).await
}

async fn who(page: &Page, name: &str) {
    text(page, "who", name).await;
}

async fn sign_in(page: &Page, url: &str) {
    page.goto(url).await;
    who(page, "Not signed in").await;
    page.click("#sign-in").await;
    who(page, "Signed in as Ada").await;
}

/// Safari keeps no `Secure` cookie on `http://127.0.0.1` and
/// `http://localhost` in a session of safaridriver, not even one without the
/// name `__Host-` (ADR 0029). So the sign-in does not last there: this is what
/// the test asserts in Safari. The rest of the cookie row is step M1.
async fn safari_keeps_no_session(server: &TestServer, page: &Page, url: &str) {
    page.goto(url).await;
    who(page, "Not signed in").await;
    page.eval("(window.before = true, null)").await;
    page.click("#sign-in").await;
    // The page, the post and the page after the redirect.
    server.wait_for_received("/cookies", 3).await;
    page.wait_for(
        "the page after the sign-in",
        "!window.before && document.readyState === 'complete'",
    )
    .await;
    who(page, "Not signed in").await;
    assert_eq!(requests(server, "POST").len(), 1);
    let gets = requests(server, "GET");
    assert_eq!(gets.len(), 2, "{gets:?}");
    assert!(!has_session(&gets[1]), "Safari kept the cookie: {gets:?}");
    note("no `Secure` cookie on plain HTTP, so sign-in and sign-out are not checked (step M1)");
}

async fn sign_in_load_again_and_sign_out(server: &TestServer, page: &Page, url: &str) {
    if browser() == "safari" {
        safari_keeps_no_session(server, page, url).await;
        return;
    }
    sign_in(page, url).await;
    page.reload().await;
    who(page, "Signed in as Ada").await;
    page.click("#sign-out").await;
    who(page, "Not signed in").await;
    page.reload().await;
    who(page, "Not signed in").await;
}

/// The requests for `/cookies` with this method, in the order of their arrival.
fn requests(server: &TestServer, method: &str) -> Vec<Received> {
    let received = server.received().into_iter();
    received
        .filter(|sent| sent.method == method && sent.path == "/cookies")
        .collect()
}

fn has_session(request: &Received) -> bool {
    request
        .header("cookie")
        .is_some_and(|cookie| cookie.contains("__Host-session="))
}

/// Matrix: cookie. Sign in, load again and sign out on `127.0.0.1`.
#[tokio::test]
#[ignore = "needs any browser"]
async fn the_cookie_lasts_and_ends_on_the_ip_host() {
    let (server, page) = watched().await;
    sign_in_load_again_and_sign_out(&server, &page, &server.url("/cookies")).await;
}

/// Matrix: cookie. Sign in, load again and sign out on `localhost`.
#[tokio::test]
#[ignore = "needs any browser"]
async fn the_cookie_lasts_and_ends_on_localhost() {
    let (server, page) = watched().await;
    sign_in_load_again_and_sign_out(&server, &page, &server.localhost_url("/cookies")).await;
}

/// Matrix: cookie, `Lax`. A link from the other site arrives with the session
/// cookie of the target, a form post from it does not, so it cannot sign out.
async fn lax(target: fn(&TestServer, &str) -> String, other: fn(&TestServer, &str) -> String) {
    if browser() == "safari" {
        note("not checked: there is no `Secure` cookie to send on plain HTTP (step M1)");
        return;
    }
    let (server, page) = watched().await;
    let cookies = target(&server, "/cookies");
    sign_in(&page, &cookies).await;
    let from = other(&server, &format!("/outside?to={cookies}"));

    page.goto(&from).await;
    let seen = requests(&server, "GET").len();
    page.click("#link").await;
    who(&page, "Signed in as Ada").await;
    let after = requests(&server, "GET");
    assert!(after.len() > seen, "the link asked for the page");
    assert!(has_session(&after[seen]), "a link sends the cookie");

    page.goto(&from).await;
    page.click("#post").await;
    let origin = other(&server, "");
    page.wait_for(
        "the answer to the post",
        "location.pathname === '/cookies' && document.readyState === 'complete'",
    )
    .await;
    let posts = requests(&server, "POST");
    let crossed: Vec<_> = posts
        .iter()
        .filter(|post| post.header("origin") == Some(&origin))
        .collect();
    assert!(!crossed.is_empty(), "the other site posted: {posts:?}");
    for post in crossed {
        assert!(!has_session(post), "a post from another site has no cookie");
    }
    page.goto(&cookies).await;
    who(&page, "Signed in as Ada").await;
}

/// Matrix: cookie. From `localhost` to `127.0.0.1`.
#[tokio::test]
#[ignore = "needs any browser"]
async fn from_localhost_a_link_sends_the_cookie_and_a_post_does_not() {
    lax(TestServer::url, TestServer::localhost_url).await;
}

/// Matrix: cookie. From `127.0.0.1` to `localhost`.
#[tokio::test]
#[ignore = "needs any browser"]
async fn from_the_ip_host_a_link_sends_the_cookie_and_a_post_does_not() {
    lax(TestServer::localhost_url, TestServer::url).await;
}
