//! `/`: the list, and the form that adds an item.
//!
//! `page` answers GET. `action` answers the POST of the form to the same URL.
//! Without JavaScript, the browser posts the form directly. With JavaScript
//! enabled, weave progressively enhances the form so it submits via `fetch`
//! without a full page reload.

use weave::{Cookie, PageRequest, PageResult, View, view};

use crate::store::Todos;

/// The longest item, in characters.
const LONGEST: usize = 100;

fn items(request: &PageRequest) -> Vec<String> {
    request.state::<Todos>().map(Todos::all).unwrap_or_default()
}

/// The list and the form. `problem` is the text of an error to show.
fn list(items: Vec<String>, notice: Option<&str>, problem: Option<&str>, typed: &str) -> View {
    let rows: Vec<View> = items
        .into_iter()
        .map(|item| view! { <li>{item}</li> })
        .collect();
    let notice = notice.map(|text| view! { <p class="notice" role="status">{text.to_owned()}</p> });
    let invalid = if problem.is_some() { "true" } else { "false" };
    let problem = problem.map(|text| view! { <p class="problem" role="alert">{text.to_owned()}</p> });
    view! {
        <h1>"Todos"</h1>
        {notice}
        <ul>{rows}</ul>
        <form method="post">
            <label>"New item " <input name="item" value=typed.to_owned() maxlength="100" required aria-invalid=invalid/></label>
            <button type="submit"><span class="idle">"Add"</span><span class="sending">"Adding…"</span></button>
            // The form script marks the form. The style sheet shows the text.
            <p class="send-problem offline" role="alert">"Could not reach the server. Your text is still here. Try again."</p>
            <p class="send-problem failed" role="alert">"The server had a problem. Your text is still here. Try again."</p>
        </form>
        {problem}
    }
}

pub async fn page(request: PageRequest) -> PageResult {
    // The flash cookie says that an item was added. The page shows it once.
    let notice = request.cookie("flash").map(|_| "Added.");
    let page = PageResult::from(list(items(&request), notice, None, ""));
    if notice.is_some() {
        page.cookie(Cookie::remove("flash").not_secure())
    } else {
        page
    }
}

pub async fn action(request: PageRequest) -> PageResult {
    let item = request.form("item").unwrap_or_default().trim().to_owned();
    let problem = if item.is_empty() {
        "Type an item first."
    } else if item.chars().count() > LONGEST {
        "The item is too long."
    } else {
        if let Some(todos) = request.state::<Todos>() {
            todos.add(item);
        }
        // Redirect after a successful post: a reload does not post again.
        // The flash cookie carries the message to the next page. It is not
        // `Secure` because the example runs on plain HTTP; use the default
        // when the site has HTTPS.
        return PageResult::Redirect("/".to_owned())
            .cookie(Cookie::new("flash", "added").not_secure());
    };
    // The form shows again with the text that the user typed, and with
    // status 422: the browser does not store the answer.
    PageResult::from(list(items(&request), None, Some(problem), &item)).status(422)
}
