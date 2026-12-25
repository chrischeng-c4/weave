//! Less common cases of the links and forms of a marked page (ADR 0031).

use std::sync::PoisonError;
use std::sync::atomic::Ordering;

use weave_browser_test::{Page, PostRule, TestServer};

use super::clean;
use super::firefox;
use super::hub::Hub;
use super::links::{
    Base, Run, Site, address, feeds, fetches, go, heading, loaded_again, open, open_at, open_with,
    same_document, serve, settle, site,
};
use super::the_load_ended_the_post;

/// Waits for the `<h1>` of the marked `<main>`.
async fn region_heading(page: &Page, text: &str) {
    page.wait_for(
        &format!("the heading {text} in the region"),
        &format!("document.querySelector('main[data-weave-shell] h1')?.textContent === '{text}'"),
    )
    .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_answer_to_a_form_goes_into_the_marked_main() {
    let mut aside = site(Base::Root);
    aside.aside = true;
    let run = open_with(aside, "/form", false).await;
    let page = &run.page;
    page.mark_window().await;
    page.click("#stay").await;
    region_heading(page, "Sent").await;
    page.expect(
        "the other main is as it was",
        "document.querySelector('#aside h1').textContent === 'Aside'",
    )
    .await;
    page.click("main[data-weave-shell] #away").await;
    region_heading(page, "Reports").await;
    same_document(page).await;
}

/// The browser on a marked page, with a handler of `beforeunload` that does not
/// object to the browser and counts what the browser asks.
async fn counts_the_questions(page: &Page) {
    page.eval(
        "addEventListener('beforeunload', e => { \
         if (e.isTrusted) sessionStorage.asked = (+sessionStorage.asked || 0) + 1; \
         else e.preventDefault() })",
    )
    .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn back_to_the_address_without_its_fragment_asks_one_time() {
    let run = open("/doc").await;
    let page = &run.page;
    go(page, "/reports").await;
    heading(page, "Reports").await;
    go(page, "/doc#end").await;
    heading(page, "Doc").await;
    counts_the_questions(page).await;
    page.mark_window().await;
    page.eval("history.go(-2)").await;
    loaded_again(page).await;
    address(page, &run, "/doc").await;
    settle(page).await;
    page.expect("one question", "sessionStorage.asked === '1'")
        .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn back_to_a_fragment_of_the_address_loads_it_when_the_browser_asks() {
    let run = open("/doc#end").await;
    let page = &run.page;
    page.mark_window().await;
    page.click("#self").await;
    address(page, &run, "/doc").await;
    counts_the_questions(page).await;
    page.eval("history.back()").await;
    loaded_again(page).await;
    address(page, &run, "/doc#end").await;
}

/// Another server with the same app, whose answers each origin can read.
async fn readable(open_policy: &Site) -> (TestServer, Hub, Hub) {
    let (hub, page_hub) = (Hub::new(), Hub::new());
    let router = open_policy
        .router(feeds(&hub, &page_hub))
        .layer(axum::middleware::map_response(
            |mut response: axum::response::Response| async move {
                response.headers_mut().insert(
                    axum::http::header::ACCESS_CONTROL_ALLOW_ORIGIN,
                    axum::http::header::HeaderValue::from_static("*"),
                );
                response
            },
        ));
    (TestServer::start(router).await, hub, page_hub)
}

/// The app without a policy, and the address of the same app on another origin,
/// which the app can send the browser to.
async fn two_origins(path: &str) -> (Run, (TestServer, Hub, Hub), String) {
    let mut open_policy = site(Base::Root);
    open_policy.open_policy = true;
    let other = readable(&open_policy).await;
    let target = other.0.url("/reports");
    let run = open_with(open_policy, path, false).await;
    (run, other, target)
}

fn abroad(run: &Run, target: &str) {
    let mut held = run
        .site
        .switches
        .abroad
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    *held = Some(target.to_owned());
}

async fn on_the_other_origin(page: &Page, target: &str) {
    page.wait_for(
        "the other origin",
        &format!("location.href === '{target}' && document.readyState === 'complete'"),
    )
    .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn back_to_an_entry_that_moved_to_another_origin_goes_there() {
    let (run, _other, target) = two_origins("/doc").await;
    let page = &run.page;
    go(page, "/reports").await;
    heading(page, "Reports").await;
    abroad(&run, &target);
    page.eval("history.back()").await;
    on_the_other_origin(page, &target).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_form_that_redirects_to_another_origin_goes_there() {
    let (run, _other, target) = two_origins("/form").await;
    let page = &run.page;
    abroad(&run, &target);
    page.click("#abroad").await;
    on_the_other_origin(page, &target).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn an_answer_that_a_page_load_would_not_show_is_not_swapped_in() {
    for header in [
        ("content-disposition", "attachment; filename=\"doc.html\""),
        ("content-security-policy", "default-src 'self'; sandbox"),
        ("content-type", "text/plain; charset=utf-8"),
        // Chrome downloads each type but `inline`.
        ("content-disposition", "form-data; name=doc"),
        ("content-security-policy", "default-src 'self';\tsandbox"),
    ] {
        let run = open("/").await;
        let page = &run.page;
        *run.site
            .switches
            .header
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(header);
        page.mark_window().await;
        go(page, "/doc").await;
        loaded_again(page).await;
        heading(page, "Doc").await;
    }
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_meta_of_a_noscript_is_not_added_to_the_head() {
    let run = open("/").await;
    let page = &run.page;
    page.mark_window().await;
    page.click("#to-reports").await;
    heading(page, "Reports").await;
    page.expect(
        "no meta",
        "!document.head.querySelector('meta[name=robots]')",
    )
    .await;
    same_document(page).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn an_image_of_a_noscript_in_the_head_leaves_the_metadata() {
    let run = open("/").await;
    let page = &run.page;
    page.mark_window().await;
    page.click("#to-reports").await;
    heading(page, "Reports").await;
    page.expect(
        "the metadata of the new page",
        "document.head.querySelector('meta[name=description]')?.content === 'Reports' \
         && document.head.querySelector('link[rel=canonical]')?.getAttribute('href') === '/reports'",
    )
    .await;
    same_document(page).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn an_answer_to_a_form_without_a_head_leaves_the_head() {
    let run = open("/form").await;
    let page = &run.page;
    page.mark_window().await;
    page.click("#fragment").await;
    page.wait_for("the answer", "!!document.getElementById('bad')")
        .await;
    page.expect(
        "the head as it was",
        "document.title === 'Form' \
         && document.head.querySelector('meta[name=description]')?.content === 'Form'",
    )
    .await;
    same_document(page).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_answer_to_a_form_is_not_shown_after_back_without_a_frame() {
    let run = open("/doc").await;
    let page = &run.page;
    go(page, "/form").await;
    heading(page, "Form").await;
    page.eval("document.querySelector('main').removeAttribute('data-weave-frame')")
        .await;
    page.click("#wait").await;
    page.wait_for_posts(1).await;
    // Back loads the page, and the browser stays: the answer is 204.
    run.site.switches.stay.store(true, Ordering::SeqCst);
    page.eval("history.back()").await;
    page.wait_for_requests("/doc", 2).await;
    if firefox() {
        the_load_ended_the_post(page).await;
    }
    run.site.switches.send.notify_one();
    settle(page).await;
    heading(page, "Form").await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn an_answer_that_is_not_html_to_an_old_form_is_dropped() {
    let run = open("/form").await;
    let page = &run.page;
    page.mark_window().await;
    page.click("#wait-notes").await;
    page.wait_for_posts(1).await;
    page.click("#away").await;
    heading(page, "Reports").await;
    run.site.switches.send.notify_one();
    settle(page).await;
    heading(page, "Reports").await;
    same_document(page).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_focus_stays_in_the_form_after_its_answer() {
    let run = open("/form").await;
    let page = &run.page;
    page.click("#stay").await;
    heading(page, "Sent").await;
    page.wait_for("the field", "document.activeElement?.id === 'again-field'")
        .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_fragment_with_other_letters_is_found() {
    let run = open("/").await;
    let page = &run.page;
    page.mark_window().await;
    go(page, "/reports#caf%C3%A9").await;
    heading(page, "Reports").await;
    page.wait_for("the focus", "document.activeElement?.id === 'café'")
        .await;
    same_document(page).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_click_shows_the_late_parts_of_the_answer() {
    let run = open("/").await;
    let page = &run.page;
    page.mark_window().await;
    go(page, "/late").await;
    page.wait_for(
        "the late part",
        "!!document.querySelector('main #late-part')",
    )
    .await;
    page.expect(
        "no box of its own",
        "getComputedStyle(document.querySelector('main weave-suspense')).display === 'contents'",
    )
    .await;
    same_document(page).await;
    clean(page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_link_of_an_island_keeps_its_mark() {
    let run = open("/").await;
    let page = &run.page;
    page.eval(
        "const a=document.createElement('a');a.id='own';a.setAttribute('href','/reports');\
         a.setAttribute('aria-current','true');\
         document.querySelector('#shell weave-island').append(a)",
    )
    .await;
    page.click("#to-reports").await;
    heading(page, "Reports").await;
    page.expect(
        "as before",
        "document.getElementById('own').getAttribute('aria-current') === 'true'",
    )
    .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_form_of_a_dialog_leaves_a_click_that_waits() {
    let run = open("/").await;
    let page = &run.page;
    page.mark_window().await;
    page.on_path("/reports", PostRule::Hold);
    page.click("#to-reports").await;
    page.wait_for_requests("/reports", 1).await;
    page.eval(
        "const f=document.createElement('form');f.method='dialog';\
         document.querySelector('main').append(f);f.requestSubmit()",
    )
    .await;
    settle(page).await;
    page.release_requests();
    heading(page, "Reports").await;
    same_document(page).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_redirect_keeps_the_fragment_of_the_link() {
    let run = open("/").await;
    let page = &run.page;
    page.mark_window().await;
    go(page, "/old#end").await;
    heading(page, "Doc").await;
    address(page, &run, "/doc#end").await;
    page.wait_for("the focus", "document.activeElement?.id === 'end'")
        .await;
    same_document(page).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_user_who_stays_keeps_the_address_of_a_page_without_a_frame() {
    let run = open("/doc").await;
    let page = &run.page;
    page.click("#to-reports").await;
    heading(page, "Reports").await;
    page.eval(
        "document.querySelector('main').removeAttribute('data-weave-frame'); \
         addEventListener('beforeunload', e => { if (!e.isTrusted) e.preventDefault() })",
    )
    .await;
    run.site.switches.stay.store(true, Ordering::SeqCst);
    page.eval("history.back()").await;
    page.wait_for_requests("/doc", 2).await;
    settle(page).await;
    address(page, &run, "/reports").await;
    heading(page, "Reports").await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_click_starts_the_islands_of_a_page_that_has_the_first_one() {
    let mut quiet = site(Base::Root);
    quiet.quiet = true;
    let (server, _hub, page_hub) = serve(quiet, false).await;
    let page = Page::open().await;
    page.goto(&server.url("/")).await;
    page.mark_window().await;
    page.click("#to-reports").await;
    heading(&page, "Reports").await;
    let _stream = page_hub.nth(0).await;
    same_document(&page).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_redirect_of_a_form_while_back_waits_leaves_the_entry_of_the_content() {
    let run = open("/doc").await;
    let page = &run.page;
    page.mark_window().await;
    go(page, "/form").await;
    heading(page, "Form").await;
    page.on_path("/doc", PostRule::Hold);
    page.eval("history.back()").await;
    page.wait_for_requests("/doc", 2).await;
    page.click("#home").await;
    heading(page, "Home").await;
    page.release_requests();
    page.eval("history.back()").await;
    heading(page, "Form").await;
    address(page, &run, "/form").await;
    same_document(page).await;
}

/// A form that the browser sends ends a click that waits.
async fn the_browser_sends_a_form(plain_forms: bool) {
    let mut forms = site(Base::Root);
    forms.plain_forms = plain_forms;
    let run = open_with(forms, "/", false).await;
    let page = &run.page;
    page.mark_window().await;
    page.on_path("/reports", PostRule::Hold);
    page.click("#to-reports").await;
    page.wait_for_requests("/reports", 1).await;
    // The answer is 204, so the browser stays on the page.
    page.eval(
        "const f=document.createElement('form');f.action='/nothing';\
         document.querySelector('main').append(f);f.requestSubmit()",
    )
    .await;
    page.wait_for_cancelled(1).await;
    page.release_requests();
    settle(page).await;
    heading(page, "Home").await;
    page.expect("not busy", "!document.querySelector('[aria-busy]')")
        .await;
    same_document(page).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_form_of_the_browser_ends_a_click_that_waits() {
    the_browser_sends_a_form(false).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_form_ends_a_click_that_waits_without_the_enhanced_forms() {
    the_browser_sends_a_form(true).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn one_post_is_on_its_way_at_a_time() {
    let run = open("/form").await;
    let page = &run.page;
    page.mark_window().await;
    page.eval(
        "const f=document.querySelector('main form').cloneNode(true);f.id='second';\
         document.querySelector('main').append(f)",
    )
    .await;
    page.click("#wait").await;
    page.wait_for_posts(1).await;
    page.click("#second button[value=stay]").await;
    settle(page).await;
    run.site.switches.send.notify_one();
    heading(page, "Late answer").await;
    page.ensure(
        run.site.switches.posts.load(Ordering::SeqCst) == 1,
        "one post",
    )
    .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_click_reads_the_address_that_an_island_wrote() {
    let run = open("/doc").await;
    let page = &run.page;
    page.mark_window().await;
    page.eval("history.replaceState(history.state, '', '/doc?tab=2')")
        .await;
    page.click("#part").await;
    address(page, &run, "/doc?tab=2#end").await;
    settle(page).await;
    page.ensure(fetches(page, &run.url("/doc?tab=2")) == 0, "no request")
        .await;
    same_document(page).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_browser_does_not_restore_the_scroll_after_a_swap() {
    let run = open("/").await;
    let page = &run.page;
    page.click("#to-reports").await;
    heading(page, "Reports").await;
    page.expect("manual", "history.scrollRestoration === 'manual'")
        .await;
    // For a reload, which the browser restores itself.
    page.eval("dispatchEvent(new PageTransitionEvent('pagehide'))")
        .await;
    page.expect("auto", "history.scrollRestoration === 'auto'")
        .await;
    // As the browser does when it takes the page from its cache.
    page.eval(
        "history.scrollRestoration = 'auto'; dispatchEvent(new PageTransitionEvent('pageshow'))",
    )
    .await;
    page.expect("manual again", "history.scrollRestoration === 'manual'")
        .await;
}

/// Click, Back, Forward, the focus and a form below a path.
async fn a_tour(base: Base) {
    let run = open_at(base, "/").await;
    let page = &run.page;
    page.mark_window().await;
    page.click("#to-reports").await;
    heading(page, "Reports").await;
    page.wait_for(
        "the focus on the heading",
        "document.activeElement === document.querySelector('main h1')",
    )
    .await;
    page.eval("history.back()").await;
    heading(page, "Home").await;
    address(page, &run, "/").await;
    page.eval("history.forward()").await;
    heading(page, "Reports").await;
    address(page, &run, "/reports").await;
    go(page, &run.site.url("/form")).await;
    heading(page, "Form").await;
    page.click("#stay").await;
    heading(page, "Sent").await;
    address(page, &run, "/form").await;
    go(page, &run.site.url("/form")).await;
    heading(page, "Form").await;
    page.click("#reports").await;
    heading(page, "Reports").await;
    address(page, &run, "/reports").await;
    page.expect(
        "a meta of weave stays",
        "!!document.head.querySelector('meta[name=weave-base-path]')",
    )
    .await;
    same_document(page).await;
    clean(page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_tour_under_a_base_path() {
    a_tour(Base::Stripped).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_tour_under_a_nested_base_path() {
    a_tour(Base::Nested).await;
}

/// A post is on its way on `/form`, and the browser stays on the page when it
/// is asked to load `/doc`. The post is sent without a gesture of the user, so
/// the browser asks nothing before it leaves. `first` runs before the post.
async fn a_post_waits(first: &str) -> Run {
    let run = open("/form").await;
    run.page.eval(first).await;
    run.page
        .eval("document.querySelector('main form').requestSubmit(document.getElementById('wait'))")
        .await;
    run.page.wait_for_posts(1).await;
    run.site.switches.stay.store(true, Ordering::SeqCst);
    run
}
/// A link that the browser follows, clicked by a script.
const LEAVE: &str = "const a=document.createElement('a');a.href='/doc';a.dataset.weaveReload='';\
     document.querySelector('main').append(a);a.click()";

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_answer_to_a_form_is_not_shown_after_the_browser_leaves() {
    let run = a_post_waits("null").await;
    let page = &run.page;
    page.eval(LEAVE).await;
    page.wait_for_requests("/doc", 1).await;
    if firefox() {
        the_load_ended_the_post(page).await;
    }
    run.site.switches.send.notify_one();
    settle(page).await;
    heading(page, "Form").await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_answer_to_a_form_is_shown_when_a_handler_objects_to_leaving() {
    // Without a gesture of the user the browser does not ask, and goes on.
    let run = a_post_waits("addEventListener('beforeunload', e => e.preventDefault())").await;
    let page = &run.page;
    page.eval(LEAVE).await;
    page.wait_for_requests("/doc", 1).await;
    run.site.switches.send.notify_one();
    if firefox() {
        the_load_ended_the_post(page).await;
        heading(page, "Form").await;
    } else {
        heading(page, "Late answer").await;
    }
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_request_whose_answer_is_not_taken_is_stopped() {
    let stays = site(Base::Root);
    stays.switches.stay.store(true, Ordering::SeqCst);
    let (server, _hub, _page_hub) = serve(stays, false).await;
    let page = Page::open().await;
    page.run_before_load(
        "const real = window.fetch; \
         window.fetch = (url, options) => { if (options?.signal) window.signal = options.signal; return real(url, options) }",
    )
    .await;
    page.goto(&server.url("/")).await;
    super::links::ready(&page).await;
    // A stream that does not end, and is no page. The browser gets 204 for it.
    go(&page, "/notes").await;
    page.wait_for("the request is stopped", "window.signal?.aborted === true")
        .await;
}
