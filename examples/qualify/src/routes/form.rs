//! `/form`: an enhanced form, sent urlencoded (M5).

use weave::{PageRequest, PageResult, View, view};

use crate::islands::loaded_at::{LoadedAt, LoadedAtProps};

fn form(sent: bool, error: bool) -> View {
    let done = sent.then(|| view! { <p id="sent" role="status">"Your message was sent."</p> });
    let problem = error.then(|| view! { <p id="message-error">"Write a message."</p> });
    let invalid = if error { "true" } else { "false" };
    let described = if error { "message-error" } else { "" };
    view! {
        <LoadedAt/>
        <main>
            <h1>"Form"</h1>
            {done}
            <form method="post">
                <label>
                    "Message"
                    <input
                        id="message"
                        name="message"
                        autocomplete="off"
                        aria-invalid=invalid
                        aria-describedby=described
                    />
                </label>
                {problem}
                <button id="send" type="submit">"Send"</button>
            </form>
        </main>
    }
}

pub async fn page(request: PageRequest) -> View {
    form(request.query("sent").is_some(), false)
}

pub async fn action(request: PageRequest) -> PageResult {
    if request.form("message").unwrap_or_default().trim().is_empty() {
        return PageResult::from(form(false, true)).status(422);
    }
    PageResult::Redirect("/form?sent=1".to_owned())
}
