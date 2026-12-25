//! Which leaves of the page drop the answer to a form that is on its way (ADR
//! 0031, decision 21).
//!
//! The links to a mail or a phone program are in a sandboxed frame: the browser
//! itself refuses to start another program from there. The other links to a
//! program use a name that no program has.

use std::sync::atomic::Ordering;
use std::time::Duration;

use axum::Router;
use axum::http::{StatusCode, header};
use axum::response::{Html, Response};
use axum::routing::get;
use weave_browser_test::{Page, PostRule, TestServer};

use super::firefox;
use super::hub::Hub;
use super::links::{
    Base, Run, Site, feeds, heading as region_heading, open, open_with, settle, site,
};
use super::the_load_ended_the_post;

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
    // Firefox writes no line when it does not start a program.
    if firefox() {
        return settle(page).await;
    }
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
#[ignore = "needs Chromium or Firefox"]
async fn a_link_to_an_unknown_program_keeps_the_answer_to_a_form() {
    the_answer_is_shown_after("weaveprobe:second").await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_link_to_a_mail_program_keeps_the_answer_to_a_form() {
    the_answer_is_shown_after("mailto:someone").await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_link_to_a_phone_program_keeps_the_answer_to_a_form() {
    the_answer_is_shown_after("tel:0").await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_leave_after_a_link_to_a_program_drops_the_answer_to_a_form() {
    let framed = click_while_a_post_waits("mailto:someone").await;
    let page = &framed.page;
    // The answer to this page load is 204, so the frame stays.
    click(page, "href=\"/nothing\" data-weave-reload").await;
    page.wait_for_requests("/nothing", 1).await;
    // In Firefox the load ends the post (ADR 0029). The form is in the frame.
    if firefox() {
        page.wait_for(
            "the error state of the post",
            "document.getElementById('f').contentDocument.querySelector('main form')\
             .getAttribute('data-weave-error') === 'network'",
        )
        .await;
    }
    framed.site.switches.send.notify_one();
    settle(page).await;
    heading(page, "Form").await;
}

/// The browser on `/form`, with a post on its way.
async fn posted() -> Run {
    let run = open("/form").await;
    run.page
        .eval("document.querySelector('main form').requestSubmit(document.getElementById('wait'))")
        .await;
    run.page.wait_for_posts(1).await;
    run
}

/// The page does not leave, so the answer is shown.
async fn the_answer_is_shown_after_running(script: &str) {
    let run = posted().await;
    run.page.eval(script).await;
    settle(&run.page).await;
    run.site.switches.send.notify_one();
    region_heading(&run.page, "Late answer").await;
}

/// Puts a link into the region and gives it to `then` as `a`.
fn a_link(href: &str, then: &str) -> String {
    format!(
        "(()=>{{const a=document.createElement('a');a.href='{href}';\
         document.querySelector('main').append(a);{then}}})()"
    )
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_link_to_a_program_for_the_top_window_keeps_the_answer() {
    the_answer_is_shown_after_running(&a_link("weaveprobe:top", "a.target='_top';a.click()")).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_script_that_goes_to_a_program_keeps_the_answer() {
    the_answer_is_shown_after_running("location.href='weaveprobe:script'").await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_click_that_a_handler_stops_keeps_the_answer() {
    let then = "a.addEventListener('click',e=>e.stopPropagation());a.click()";
    the_answer_is_shown_after_running(&a_link("weaveprobe:stopped", then)).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_form_for_a_program_keeps_the_answer() {
    the_answer_is_shown_after_running(
        "(()=>{const f=document.createElement('form');f.action='weaveprobe:form';\
         document.querySelector('main').append(f);f.requestSubmit()})()",
    )
    .await;
}

/// The page leaves, and the browser stays on it for the test: the answer is
/// 204. So the answer to the post is dropped.
async fn the_answer_is_dropped_after_running(run: &Run, script: &str, path: &str) {
    run.page.eval(script).await;
    run.page.wait_for_requests(path, 1).await;
    if firefox() {
        the_load_ended_the_post(&run.page).await;
    }
    run.site.switches.send.notify_one();
    settle(&run.page).await;
    region_heading(&run.page, "Form").await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_form_that_the_browser_sends_drops_the_answer() {
    let run = posted().await;
    the_answer_is_dropped_after_running(
        &run,
        "(()=>{const f=document.createElement('form');f.action='/nothing';\
         document.querySelector('main').append(f);f.requestSubmit()})()",
        "/nothing",
    )
    .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_link_of_another_origin_drops_the_answer() {
    let other = Router::new().route("/elsewhere", get(|| async { StatusCode::NO_CONTENT }));
    let other = TestServer::start(other).await;
    let run = posted().await;
    let click = a_link(&other.url("/elsewhere"), "a.click()");
    the_answer_is_dropped_after_running(&run, &click, "/elsewhere").await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_link_on_a_page_without_a_frame_drops_the_answer() {
    let run = posted().await;
    run.page
        .eval("document.querySelector('main').removeAttribute('data-weave-frame')")
        .await;
    run.site.switches.stay.store(true, Ordering::SeqCst);
    the_answer_is_dropped_after_running(&run, &a_link("/doc", "a.click()"), "/doc").await;
}

/// Each link and form without a target of its own opens another tab.
const BASE_BLANK: &str =
    "document.head.append(Object.assign(document.createElement('base'),{target:'_blank'}))";

/// Sends a new form to `/nothing`, after `set` has run on it as `f`.
fn a_form(set: &str) -> String {
    format!(
        "(()=>{{const f=document.createElement('form');f.action='/nothing';{set};\
         document.querySelector('main').append(f);f.requestSubmit()}})()"
    )
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_form_for_the_tab_of_the_base_keeps_the_answer() {
    let script = format!("{BASE_BLANK};{}", a_form("f.method='get'"));
    the_answer_is_shown_after_running(&script).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_form_with_reload_for_the_tab_of_the_base_keeps_the_answer() {
    let script = format!(
        "{BASE_BLANK};{}",
        a_form("f.method='post';f.dataset.weaveReload=''")
    );
    the_answer_is_shown_after_running(&script).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_form_with_its_own_target_under_a_base_drops_the_answer() {
    let run = posted().await;
    let script = format!("{BASE_BLANK};{}", a_form("f.target='_self'"));
    the_answer_is_dropped_after_running(&run, &script, "/nothing").await;
}

/// A form for another tab leaves a click that waits.
async fn a_click_waits_while_a_form_opens_another_tab(plain_forms: bool) {
    let mut forms = site(Base::Root);
    forms.plain_forms = plain_forms;
    let run = open_with(forms, "/", false).await;
    run.page.on_path("/reports", PostRule::Hold);
    // Without a gesture of the user, so no other tab opens.
    run.page
        .eval("document.getElementById('to-reports').click()")
        .await;
    run.page.wait_for_requests("/reports", 1).await;
    run.page
        .eval(&format!("{BASE_BLANK};{}", a_form("f.method='get'")))
        .await;
    settle(&run.page).await;
    run.page.release_requests();
    region_heading(&run.page, "Reports").await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_form_for_the_tab_of_the_base_leaves_a_click_that_waits() {
    a_click_waits_while_a_form_opens_another_tab(false).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn without_the_enhanced_forms_it_leaves_a_click_that_waits_too() {
    a_click_waits_while_a_form_opens_another_tab(true).await;
}
