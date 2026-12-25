//! What a click, Back and a form do while another one is on its way (ADR 0031,
//! decision 21), and forms on a marked page (decision 22).

use std::sync::atomic::Ordering;

use weave_browser_test::{Page, PostRule};

use super::clean;
use super::links::{
    Base, Run, address, documents, fetches, heading, loaded_again, open, open_with, same_document,
    settle, site,
};

/// The request of a click on a link to `path` waits.
async fn hold(run: &Run, path: &str) {
    run.page.on_path(&run.site.url(path), PostRule::Hold);
}

/// The browser on `from`, then on `path` by a click on `link`.
async fn then(from: &str, link: &str, title: &str) -> Run {
    let run = open(from).await;
    run.page.mark_window().await;
    run.page.click(link).await;
    heading(&run.page, title).await;
    run
}

async fn busy(page: &Page) {
    page.wait_for(
        "the region is busy",
        "document.querySelector('main').getAttribute('aria-busy') === 'true'",
    )
    .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_newer_click_aborts_the_one_that_waits_and_leaves_no_entry() {
    let run = open("/").await;
    let page = &run.page;
    page.mark_window().await;
    hold(&run, "/reports").await;
    page.click("#to-reports").await;
    busy(page).await;
    page.click("#to-doc").await;
    heading(page, "Doc").await;
    page.wait_for_cancelled(1).await;
    page.release_requests();
    settle(page).await;
    heading(page, "Doc").await;
    page.eval("history.back()").await;
    heading(page, "Home").await;
    address(page, &run, "/").await;
    same_document(page).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn back_aborts_a_click_that_waits() {
    let run = then("/", "#to-doc", "Doc").await;
    let page = &run.page;
    hold(&run, "/reports").await;
    page.click("#to-reports").await;
    busy(page).await;
    page.eval("history.back()").await;
    heading(page, "Home").await;
    page.wait_for_cancelled(1).await;
    page.release_requests();
    settle(page).await;
    heading(page, "Home").await;
    address(page, &run, "/").await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_form_aborts_a_click_that_waits() {
    let run = open("/form").await;
    let page = &run.page;
    page.mark_window().await;
    hold(&run, "/reports").await;
    page.click("#away").await;
    busy(page).await;
    page.click("#stay").await;
    page.wait_for_cancelled(1).await;
    heading(page, "Sent").await;
    page.release_requests();
    settle(page).await;
    heading(page, "Sent").await;
    address(page, &run, "/form").await;
    page.expect("not busy", "!document.querySelector('[aria-busy]')")
        .await;
    same_document(page).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_link_of_the_browser_ends_a_click_that_waits() {
    let run = open("/").await;
    let page = &run.page;
    page.mark_window().await;
    hold(&run, "/reports").await;
    page.click("#to-reports").await;
    busy(page).await;
    // The answer is 204, so the browser stays on the page.
    let nothing = run.site.url("/nothing");
    page.eval(&format!(
        "const a=document.createElement('a');a.href='{nothing}';a.dataset.weaveReload='';\
         document.querySelector('main').append(a);a.click()"
    ))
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
async fn a_fragment_and_a_download_leave_a_click_that_waits() {
    let run = open("/").await;
    let page = &run.page;
    page.mark_window().await;
    hold(&run, "/reports").await;
    page.click("#to-reports").await;
    busy(page).await;
    page.click("#jump").await;
    address(page, &run, "/#end").await;
    let notes = run.site.url("/notes");
    page.eval(&format!(
        "const a=document.createElement('a');a.href='{notes}';a.download='n.txt';\
         document.querySelector('main').append(a);a.click()"
    ))
    .await;
    settle(page).await;
    page.release_requests();
    heading(page, "Reports").await;
    address(page, &run, "/reports").await;
    same_document(page).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_second_back_aborts_the_one_that_waits() {
    let run = then("/", "#to-doc", "Doc").await;
    let page = &run.page;
    page.click("#to-reports").await;
    heading(page, "Reports").await;
    hold(&run, "/doc").await;
    page.eval("history.back()").await;
    busy(page).await;
    page.eval("history.back()").await;
    heading(page, "Home").await;
    page.wait_for_cancelled(1).await;
    page.release_requests();
    settle(page).await;
    heading(page, "Home").await;
    address(page, &run, "/").await;
    same_document(page).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_click_ends_a_back_that_waits_first() {
    let run = then("/doc", "#to-reports", "Reports").await;
    let page = &run.page;
    hold(&run, "/doc").await;
    page.eval("history.back()").await;
    busy(page).await;
    page.click("#to-home").await;
    heading(page, "Home").await;
    page.wait_for_cancelled(1).await;
    page.release_requests();
    // The entry before the click is the one of the content that was shown.
    page.eval("history.back()").await;
    heading(page, "Reports").await;
    address(page, &run, "/reports").await;
    same_document(page).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_form_ends_a_back_that_waits_first() {
    let run = then("/doc", "#to-home", "Home").await;
    let page = &run.page;
    super::links::go(page, &run.site.url("/form")).await;
    heading(page, "Form").await;
    hold(&run, "/").await;
    page.eval("history.back()").await;
    busy(page).await;
    page.click("#stay").await;
    heading(page, "Sent").await;
    page.wait_for_cancelled(1).await;
    page.release_requests();
    address(page, &run, "/form").await;
    settle(page).await;
    heading(page, "Sent").await;
    same_document(page).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_answer_to_a_form_is_not_shown_after_a_click_and_the_new_page_sends() {
    let run = open("/form").await;
    let page = &run.page;
    page.mark_window().await;
    page.click("#wait").await;
    page.wait_for_posts(1).await;
    page.click("#away").await;
    heading(page, "Reports").await;
    super::links::go(page, &run.site.url("/form")).await;
    heading(page, "Form").await;
    page.click("#stay").await;
    heading(page, "Sent").await;
    run.site.switches.send.notify_one();
    settle(page).await;
    heading(page, "Sent").await;
    // The server got the first post.
    page.ensure(
        run.site.switches.posts.load(Ordering::SeqCst) == 2,
        "two posts",
    )
    .await;
    page.ensure(
        page.cancelled()
            .iter()
            .all(|request| request.method != "POST"),
        "no post was aborted",
    )
    .await;
    same_document(page).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_answer_to_a_form_is_not_shown_after_back() {
    let run = then("/", "#to-doc", "Doc").await;
    let page = &run.page;
    super::links::go(page, &run.site.url("/form")).await;
    heading(page, "Form").await;
    page.click("#wait").await;
    page.wait_for_posts(1).await;
    page.eval("history.back()").await;
    heading(page, "Doc").await;
    run.site.switches.send.notify_one();
    settle(page).await;
    heading(page, "Doc").await;
    address(page, &run, "/doc").await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_answer_to_a_form_is_shown_after_a_move_inside_the_page() {
    let run = open("/form").await;
    let page = &run.page;
    page.mark_window().await;
    page.click("#hash").await;
    address(page, &run, "/form#end").await;
    page.click("#wait").await;
    page.wait_for_posts(1).await;
    page.eval("history.back()").await;
    address(page, &run, "/form").await;
    run.site.switches.send.notify_one();
    heading(page, "Late answer").await;
    same_document(page).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_redirect_to_the_same_shell_is_swapped() {
    let run = open("/form").await;
    let page = &run.page;
    page.mark_window().await;
    page.click("#home").await;
    heading(page, "Home").await;
    address(page, &run, "/?saved").await;
    page.expect(
        "aria-current",
        "document.getElementById('to-home').getAttribute('aria-current') === 'page'",
    )
    .await;
    same_document(page).await;
    clean(page, &[]).await;
}

async fn loads_as_a_whole(from: &str, button: &str, title: &str, path: &str) {
    let run = open(from).await;
    let page = &run.page;
    page.mark_window().await;
    page.click(button).await;
    loaded_again(page).await;
    heading(page, title).await;
    address(page, &run, path).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_login_from_a_login_page_loads_the_console_as_a_whole() {
    loads_as_a_whole("/login", "#enter", "Home", "/?saved").await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_login_from_a_login_page_without_a_frame_does_the_same() {
    loads_as_a_whole("/bare-login", "#enter", "Home", "/?saved").await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_redirect_from_the_console_to_the_login_page_loads_it_as_a_whole() {
    loads_as_a_whole("/form", "#login", "Login", "/login").await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_redirect_to_a_page_without_the_attribute_loads_it_as_a_whole() {
    let run = open("/form").await;
    let page = &run.page;
    page.mark_window().await;
    page.click("#plain").await;
    loaded_again(page).await;
    page.wait_for("the plain page", "document.getElementById('plain')")
        .await;
    address(page, &run, "/plain").await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_post_without_a_redirect_does_not_change_the_shell_key_of_the_page() {
    let run = open("/form").await;
    let page = &run.page;
    page.mark_window().await;
    page.click("#other").await;
    heading(page, "Other").await;
    same_document(page).await;
    // The redirect leads to the shell of the page, not to the one of the
    // answer before.
    page.click("#home").await;
    heading(page, "Home").await;
    same_document(page).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_redirect_after_a_new_deployment_is_swapped_and_the_next_click_loads() {
    let run = open("/form").await;
    let page = &run.page;
    page.mark_window().await;
    run.site.switches.deployed.store(true, Ordering::SeqCst);
    page.click("#home").await;
    heading(page, "Home").await;
    same_document(page).await;
    page.click("#to-reports").await;
    loaded_again(page).await;
    heading(page, "Reports").await;
}

/// The browser gets the session of another user, as a sign-in in a second tab
/// does.
async fn sign_in_as_another(run: &Run) {
    let url = run.site.url("/switch");
    run.page
        .eval(&format!("fetch('{url}').then(a => a.status)"))
        .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn after_another_session_a_click_loads_the_whole_page() {
    let run = open_with(site(Base::Root), "/", true).await;
    let page = &run.page;
    page.mark_window().await;
    page.click("#to-reports").await;
    heading(page, "Reports").await;
    same_document(page).await;
    sign_in_as_another(&run).await;
    let loads = documents(page);
    page.click("#to-home").await;
    loaded_again(page).await;
    heading(page, "Home").await;
    page.ensure(documents(page) == loads + 1, "one page load")
        .await;
    page.ensure(
        fetches(page, &run.url("/")) == 1,
        "one request of the click",
    )
    .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn after_another_session_a_form_that_redirects_loads_the_whole_page() {
    let run = open_with(site(Base::Root), "/form", true).await;
    let page = &run.page;
    page.mark_window().await;
    sign_in_as_another(&run).await;
    page.click("#home").await;
    loaded_again(page).await;
    heading(page, "Home").await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn what_a_whole_page_would_not_run_does_not_run_after_a_swap() {
    let mut open_policy = site(Base::Root);
    open_policy.open_policy = true;
    let run = open_with(open_policy, "/form", false).await;
    let page = &run.page;
    page.mark_window().await;
    page.click("#script").await;
    heading(page, "Scripted").await;
    settle(page).await;
    page.expect(
        "no script ran, the data stays and no noscript",
        "window.ran === undefined \
         && !document.querySelector('main script:not([type=\"application/ld+json\"])') \
         && document.querySelector('main script[type=\"application/ld+json\"]')?.textContent.includes('<noscript>') \
         && !document.querySelector('main noscript') \
         && !document.head.querySelector('meta[http-equiv=refresh]')",
    )
    .await;
    page.ensure(
        !page
            .requests()
            .iter()
            .any(|request| request.url.ends_with("/never")),
        "nothing of a noscript was loaded",
    )
    .await;
    same_document(page).await;
}
