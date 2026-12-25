//! What the script leaves to the browser, what loads as a whole page, the
//! `beforeunload` handlers and the focus (ADR 0031, decisions 3, 7, 18 and 19).

use std::sync::atomic::Ordering;

use axum::http::header;
use axum::response::Redirect;
use axum::routing::get;
use weave_browser_test::{Page, PostRule, TestServer};

use super::hub::Hub;
use super::links::{
    Base, Run, address, feeds, fetches, go, heading, loaded_again, open, open_at, ready,
    same_document, serve, settle, site,
};

/// Makes a link in the region and clicks it. Gives whether the script took the
/// click. The browser does not follow it.
async fn takes(page: &Page, attributes: &str, event: &str, parent: &str) -> bool {
    page.eval(&format!(
        "(()=>{{\
         const box=document.createElement('div');box.innerHTML='<div {parent}><a {attributes}>go</a></div>';\
         document.querySelector('main').append(box);\
         let took;\
         addEventListener('click',e=>{{took=e.defaultPrevented;e.preventDefault()}},{{once:true}});\
         box.querySelector('a').dispatchEvent(new MouseEvent('click',{{bubbles:true,cancelable:true,{event}}}));\
         box.remove();return took}})()"
    ))
    .await
        == true
}

async fn leaves_the_click(base: Base) {
    let run = open_at(base, "/").await;
    let page = &run.page;
    let reports = run.site.url("/reports");
    let href = format!("href=\"{reports}\"");
    let with = |more: &str| format!("{href} {more}");
    let mut cases = vec![
        (with("data-weave-reload"), "", ""),
        (href.clone(), "", "data-weave-reload"),
        (with("download"), "", ""),
        (with("target=\"_blank\""), "", ""),
        (with("target=\"other\""), "", ""),
        (href.clone(), "ctrlKey:true", ""),
        (href.clone(), "metaKey:true", ""),
        (href.clone(), "shiftKey:true", ""),
        (href.clone(), "altKey:true", ""),
        (href.clone(), "button:1", ""),
        ("href=\"http://other.invalid/reports\"".to_owned(), "", ""),
        ("href=\"mailto:someone\"".to_owned(), "", ""),
        ("href=\"#end\"".to_owned(), "", ""),
        ("name=\"top\"".to_owned(), "", ""),
        // A click in text that the user edits places the caret.
        (href.clone(), "", "contenteditable"),
    ];
    if base != Base::Root {
        cases.push(("href=\"/reports\"".to_owned(), "", ""));
        cases.push(("href=\"/teams\"".to_owned(), "", ""));
    }
    for (attributes, event, parent) in cases {
        let took = takes(page, &attributes, event, parent).await;
        page.ensure(
            !took,
            &format!("left to the browser: {attributes} {event} {parent}"),
        )
        .await;
    }
    // A `<base target>` counts for a link without a target.
    page.eval(
        "document.head.append(Object.assign(document.createElement('base'),{target:'_blank'}))",
    )
    .await;
    let took = takes(page, &href, "", "").await;
    page.ensure(!took, "the target of the base").await;
    page.eval("document.querySelector('base').remove()").await;
    // A handler of the app comes first.
    page.eval("document.addEventListener('click', e => e.preventDefault(), {once: true})")
        .await;
    page.eval(&format!(
        "document.getElementById('next').setAttribute('href','{reports}')"
    ))
    .await;
    page.eval("document.getElementById('next').click()").await;
    settle(page).await;
    page.ensure(fetches(page, &run.url("/reports")) == 0, "no request")
        .await;
    let took = takes(page, &with("target=\"_SELF\""), "", "").await;
    page.ensure(took, "a link with the target `_self`").await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn some_clicks_are_left_to_the_browser() {
    leaves_the_click(Base::Root).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn under_a_base_path_a_link_outside_of_it_is_left_too() {
    leaves_the_click(Base::Stripped).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_browser_follows_a_link_that_asks_for_a_whole_page() {
    let run = open("/").await;
    let page = &run.page;
    page.mark_window().await;
    page.eval("document.getElementById('to-reports').dataset.weaveReload = ''")
        .await;
    page.click("#to-reports").await;
    loaded_again(page).await;
    heading(page, "Reports").await;
    page.ensure(
        fetches(page, &run.url("/reports")) == 0,
        "no request of the script",
    )
    .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn without_javascript_a_link_loads_the_page() {
    let (server, _hub, _page_hub) = serve(site(Base::Root), false).await;
    let page = Page::open().await;
    page.disable_javascript().await;
    page.goto(&server.url("/")).await;
    page.mark_window().await;
    page.click("#to-reports").await;
    loaded_again(&page).await;
    heading(&page, "Reports").await;
}

/// The click ends in a page load of `path`.
async fn loads_after_a_click(run: &Run, path: &str) {
    let page = &run.page;
    page.mark_window().await;
    go(page, &run.site.url(path)).await;
    loaded_again(page).await;
    address(page, run, path).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn another_frame_loads_the_whole_page() {
    let run = open("/").await;
    loads_after_a_click(&run, "/styled").await;
    heading(&run.page, "Styled").await;
    run.page
        .ensure(fetches(&run.page, &run.url("/styled")) == 1, "asked first")
        .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_page_without_a_frame_loads_as_a_whole() {
    let run = open("/").await;
    loads_after_a_click(&run, "/bare-login").await;
    heading(&run.page, "Login").await;
    // From it, a link is left to the browser.
    loads_after_a_click(&run, "/reports").await;
    run.page
        .ensure(
            fetches(&run.page, &run.url("/reports")) == 0,
            "no request of the script",
        )
        .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn an_answer_that_is_not_html_loads_as_a_whole() {
    let run = open("/").await;
    loads_after_a_click(&run, "/notes").await;
    run.page
        .wait_for("the text", "document.body.textContent === 'plain text'")
        .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_lost_connection_ends_in_a_page_load() {
    let run = open("/").await;
    let page = &run.page;
    page.on_path(&run.site.url("/reports"), PostRule::Fail);
    page.click("#to-reports").await;
    // The request of the click, and then the page load.
    page.wait_for_requests(&run.site.url("/reports"), 2).await;
    page.ensure(
        page.requests()
            .iter()
            .any(|request| request.kind == "Document" && request.url == run.url("/reports")),
        "a page load",
    )
    .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_request_over_the_time_limit_ends_in_a_page_load() {
    let (server, _hub, _page_hub) = serve(site(Base::Root), false).await;
    let page = Page::open().await;
    page.run_before_load(
        "const set = window.setTimeout; \
         window.setTimeout = (run, time, ...rest) => set(run, time === 60000 ? 100 : time, ...rest)",
    )
    .await;
    page.goto(&server.url("/")).await;
    ready(&page).await;
    page.mark_window().await;
    page.on_path("/reports", PostRule::Hold);
    page.click("#to-reports").await;
    // The request of the click, and then the page load.
    page.wait_for_requests("/reports", 2).await;
    page.release_requests();
    loaded_again(&page).await;
    heading(&page, "Reports").await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn an_answer_of_another_origin_is_not_swapped_in() {
    // The same app, so its pages have the same frame.
    let mut open_policy = site(Base::Root);
    open_policy.open_policy = true;
    let (other, _hub, _page_hub) = {
        let (hub, page_hub) = (Hub::new(), Hub::new());
        let router = open_policy_router(&open_policy, &hub, &page_hub).layer(
            axum::middleware::map_response(|mut response: axum::response::Response| async move {
                response.headers_mut().insert(
                    header::ACCESS_CONTROL_ALLOW_ORIGIN,
                    header::HeaderValue::from_static("*"),
                );
                response
            }),
        );
        (TestServer::start(router).await, hub, page_hub)
    };
    let target = other.url("/reports");
    let (hub, page_hub) = (Hub::new(), Hub::new());
    let router = open_policy_router(&open_policy, &hub, &page_hub).route(
        "/elsewhere",
        get(move || {
            let target = target.clone();
            async move { Redirect::temporary(&target) }
        }),
    );
    let server = TestServer::start(router).await;
    let page = Page::open().await;
    page.goto(&server.url("/")).await;
    ready(&page).await;
    page.mark_window().await;
    go(&page, "/elsewhere").await;
    loaded_again(&page).await;
    heading(&page, "Reports").await;
    page.expect(
        "the other origin",
        &format!("location.href === '{}'", other.url("/reports")),
    )
    .await;
}

fn open_policy_router(site: &super::links::Site, hub: &Hub, page_hub: &Hub) -> axum::Router {
    site.router(feeds(hub, page_hub))
}

/// Each way in which a handler can object, for the event of the script only.
/// The browser fires its own event after that: the handler counts it.
const WAYS: [&str; 3] = [
    "addEventListener('beforeunload', e => { if (e.isTrusted) window.asked++; else e.preventDefault() })",
    "addEventListener('beforeunload', e => { if (e.isTrusted) window.asked++; else e.returnValue = 'unsaved' })",
    "window.onbeforeunload = e => { if (e.isTrusted) window.asked++; else return 'unsaved' }",
];

async fn a_handler_that_objects(base: Base, way: &str) {
    let run = open_at(base, "/doc").await;
    let doc = run.site.url("/doc");
    let page = &run.page;
    page.mark_window().await;
    page.click("#to-reports").await;
    heading(page, "Reports").await;
    page.eval(&format!("window.asked = 0; {way}")).await;
    run.site.switches.stay.store(true, Ordering::SeqCst);
    let requests = |run: &Run| fetches(&run.page, &run.url("/doc"));
    let before = requests(&run);

    // Back: the browser asks, and the user stays.
    page.eval("history.back()").await;
    page.wait_for("the browser asks", "window.asked === 1")
        .await;
    page.wait_for_requests(&doc, 2).await;
    address(page, &run, "/reports").await;
    heading(page, "Reports").await;

    // A click: the script leaves it to the browser.
    page.click("#to-doc").await;
    page.wait_for("the browser asks", "window.asked === 2")
        .await;
    page.wait_for_requests(&doc, 3).await;
    settle(page).await;
    address(page, &run, "/reports").await;
    heading(page, "Reports").await;
    page.ensure(requests(&run) == before, "no request of the script")
        .await;
    same_document(page).await;

    // The user leaves with Back.
    run.site.switches.stay.store(false, Ordering::SeqCst);
    page.eval("history.back()").await;
    loaded_again(page).await;
    heading(page, "Doc").await;
    address(page, &run, "/doc").await;
    // One more Back does not return to the page just left.
    page.eval("history.back()").await;
    settle(page).await;
    address(page, &run, "/doc").await;
    page.expect(
        "not the page just left",
        "document.querySelector('h1').textContent === 'Doc'",
    )
    .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_handler_that_prevents_the_default_stops_a_click_and_back() {
    a_handler_that_objects(Base::Root, WAYS[0]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_handler_that_sets_a_return_value_stops_a_click_and_back() {
    a_handler_that_objects(Base::Root, WAYS[1]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_handler_that_returns_a_text_stops_a_click_and_back() {
    a_handler_that_objects(Base::Root, WAYS[2]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_handler_stops_a_click_and_back_under_a_base_path() {
    a_handler_that_objects(Base::Stripped, WAYS[0]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_handler_stops_a_click_and_back_under_a_nested_base_path() {
    a_handler_that_objects(Base::Nested, WAYS[0]).await;
}

/// The element has the focus.
async fn focused(page: &Page, element: &str) {
    page.wait_for(
        &format!("the focus on {element}"),
        &format!("document.activeElement === document.querySelector('{element}')"),
    )
    .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn after_a_click_the_heading_has_the_focus() {
    let run = open("/").await;
    let page = &run.page;
    page.mark_window().await;
    page.click("#to-reports").await;
    heading(page, "Reports").await;
    focused(page, "main h1").await;
    page.expect(
        "a heading that can have the focus",
        "document.querySelector('main h1').getAttribute('tabindex') === '-1'",
    )
    .await;
    page.eval("history.back()").await;
    heading(page, "Home").await;
    focused(page, "main h1").await;
    // By keyboard.
    page.eval("document.getElementById('to-doc').focus()").await;
    page.press("Enter").await;
    heading(page, "Doc").await;
    focused(page, "main h1").await;
    same_document(page).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_focus_goes_to_what_the_new_region_asks_for() {
    let run = open("/").await;
    let page = &run.page;
    for (path, element) in [
        ("/invalid", "#wrong"),
        ("/auto", "#auto"),
        ("/bare", "main"),
        ("/reports#end", "#end"),
    ] {
        go(page, path).await;
        focused(page, element).await;
    }
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_focus_stays_in_a_field_of_the_shell() {
    let run = open("/").await;
    let page = &run.page;
    page.on_path("/reports", PostRule::Hold);
    page.click("#to-reports").await;
    page.wait_for_requests("/reports", 1).await;
    page.eval("document.getElementById('search').focus()").await;
    page.release_requests();
    heading(page, "Reports").await;
    focused(page, "#search").await;
}
