//! `/swap_start`: an enhanced form on a page without an island. Its answers
//! have the island of `/swap`.

use weave::{PageRequest, PageResult, View, view};

pub async fn page(_request: PageRequest) -> View {
    view! {
        <h1>"Start"</h1>
        <form id="enhanced" method="post" action="/swap_start">
            <input name="word"/>
            <button type="submit">"Send"</button>
        </form>
    }
}

pub async fn action(request: PageRequest) -> PageResult {
    if request.form("word").unwrap_or_default().is_empty() {
        PageResult::from(super::swap::content(None, Some("Type a word."))).status(422)
    } else {
        PageResult::Redirect("/swap".to_owned())
    }
}
