//! `/swap`: an enhanced form next to an island, both inside `<main>`.
//!
//! An empty word gets status 422. Another word redirects to this page, and a
//! flash cookie shows a notice one time.

use weave::{Cookie, PageRequest, PageResult, View, view};

use crate::islands::swap::{SwapProbe, SwapProbeProps};

pub(crate) fn content(notice: Option<&str>, problem: Option<&str>) -> View {
    let notice = notice.map(|text| view! { <p class="notice">{text.to_owned()}</p> });
    let problem = problem.map(|text| view! { <p class="problem">{text.to_owned()}</p> });
    view! {
        <h1>"Swap"</h1>
        {notice}
        {problem}
        <SwapProbe/>
        <form id="enhanced" method="post" action="/swap">
            <input name="word"/>
            <button type="submit">"Send"</button>
        </form>
        <form id="plain" method="post" action="/swap" data-weave-reload>
            <button type="submit">"Reload"</button>
        </form>
    }
}

pub async fn page(request: PageRequest) -> PageResult {
    let notice = request.cookie("flash").map(|_| "Saved.");
    let page = PageResult::from(content(notice, None));
    if notice.is_some() {
        page.cookie(Cookie::remove("flash").not_secure())
    } else {
        page
    }
}

pub async fn action(request: PageRequest) -> PageResult {
    if request.form("word").unwrap_or_default().is_empty() {
        PageResult::from(content(None, Some("Type a word."))).status(422)
    } else {
        PageResult::Redirect("/swap".to_owned())
            .cookie(Cookie::new("flash", "saved").not_secure())
    }
}
