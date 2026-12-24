//! A link to another program, such as `mailto:`, while a post is on its way
//! (ADR 0031, decision 21).
//!
//! The page is in a sandboxed frame: the browser itself refuses to start another
//! program from there. It still fires `beforeunload`.

use std::time::Duration;

use axum::http::header;
use axum::response::{Html, Response};
use axum::routing::get;
use weave_browser_test::{Page, TestServer};

use super::hub::Hub;
use super::links::{Base, Site, feeds, settle, site};

const WRAPPER: &str = "<!doctype html><title>wrapper</title>\
    <iframe id=f src=/form sandbox=\"allow-scripts allow-same-origin allow-forms\"></iframe>";

/// What the browser writes when it refuses to start the program.
const REFUSED: &str = "external protocol blocked by sandbox";

struct Framed {
    _server: TestServer,
    _hubs: (Hub, Hub),
    page: Page,
    site: Site,
}

/// Clicks a new link in the region of the framed page.
async fn click(page: &Page, attributes: &str) {
    page.eval(&format!(
        "(()=>{{const d=document.getElementById('f').contentDocument;\
         const box=d.createElement('div');box.innerHTML='<a {attributes}>go</a>';\
         d.querySelector('main').append(box);box.firstChild.click()}})()"
    ))
    .await;
}

/// Waits until the browser has refused `count` programs.
async fn refused(page: &Page, count: usize) {
    for _ in 0..100 {
        if page
            .console()
            .iter()
            .filter(|line| line.contains(REFUSED))
            .count()
            >= count
        {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    page.ensure(
        false,
        &format!("{count} refused programs: {:?}", page.console()),
    )
    .await;
}

async fn heading(page: &Page, text: &str) {
    page.wait_for(
        &format!("the heading {text} in the frame"),
        &format!(
            "document.getElementById('f').contentDocument?.querySelector('main h1')?.textContent === '{text}'"
        ),
    )
    .await;
}

/// The framed form, with a post on its way, and then a click on `href`.
async fn click_while_a_post_waits(href: &str) -> Framed {
    let mut framed = site(Base::Root);
    framed.open_policy = true;
    let (hub, page_hub) = (Hub::new(), Hub::new());
    let router = framed
        .router(feeds(&hub, &page_hub))
        .route("/wrapper", get(|| async { Html(WRAPPER) }))
        .layer(axum::middleware::map_response(
            |mut response: Response| async {
                response.headers_mut().remove(header::X_FRAME_OPTIONS);
                response
                    .headers_mut()
                    .remove(header::CONTENT_SECURITY_POLICY);
                response
            },
        ));
    let server = TestServer::start(router).await;
    let page = Page::open().await;
    page.goto(&server.url("/wrapper")).await;
    heading(&page, "Form").await;
    // Before a program with a name is asked for: the browser does refuse here.
    click(&page, "href=\"weaveprobe:first\"").await;
    refused(&page, 1).await;
    page.eval(
        "(()=>{const d=document.getElementById('f').contentDocument;\
         d.querySelector('main form').requestSubmit(d.getElementById('wait'))})()",
    )
    .await;
    page.wait_for_posts(1).await;
    click(&page, &format!("href=\"{href}\"")).await;
    refused(&page, 2).await;
    Framed {
        _server: server,
        _hubs: (hub, page_hub),
        page,
        site: framed,
    }
}

async fn the_answer_is_shown_after(href: &str) {
    let framed = click_while_a_post_waits(href).await;
    framed.site.switches.send.notify_one();
    heading(&framed.page, "Late answer").await;
}

#[tokio::test]
#[ignore = "needs Chromium"]
async fn a_link_to_an_unknown_program_keeps_the_answer_to_a_form() {
    the_answer_is_shown_after("weaveprobe:second").await;
}

#[tokio::test]
#[ignore = "needs Chromium"]
async fn a_link_to_a_mail_program_keeps_the_answer_to_a_form() {
    the_answer_is_shown_after("mailto:someone").await;
}

#[tokio::test]
#[ignore = "needs Chromium"]
async fn a_link_to_a_phone_program_keeps_the_answer_to_a_form() {
    the_answer_is_shown_after("tel:0").await;
}

#[tokio::test]
#[ignore = "needs Chromium"]
async fn a_leave_after_a_link_to_a_program_drops_the_answer_to_a_form() {
    let framed = click_while_a_post_waits("mailto:someone").await;
    let page = &framed.page;
    // The answer to this page load is 204, so the frame stays.
    click(page, "href=\"/nothing\" data-weave-reload").await;
    page.wait_for_requests("/nothing", 1).await;
    framed.site.switches.send.notify_one();
    settle(page).await;
    heading(page, "Form").await;
}
