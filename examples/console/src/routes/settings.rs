//! `/settings`: an enhanced form. It works without JavaScript, and with it the
//! answer replaces only `<main>`.

use weave::{Head, HeadProps, PageRequest, PageResult, View, view};

use crate::session::{login, to_sign_in};
use crate::shell::console;
use crate::store::Notes;

/// The most characters of a note.
const LONGEST: usize = 200;

/// The page with the form. `error` says why the last note was not saved.
fn form(request: &PageRequest, user: &str, note: &str, error: bool) -> View {
    let invalid = if error { "true" } else { "false" };
    let described = if error { "note-error" } else { "" };
    let problem = error.then(|| {
        view! { <p id="note-error">"Write a note of 1 to 200 characters."</p> }
    });
    let saved = request
        .state::<Notes>()
        .map(|notes| notes.get(user))
        .filter(|saved| !saved.is_empty())
        .map(|saved| view! { <p>"Your note: " <b id="saved">{saved}</b></p> });
    let note = note.to_owned();
    view! {
        <Head><title>"Settings - Console"</title></Head>
        <h1>"Settings"</h1>
        {saved}
        <form method="post">
            <label>
                "Note "
                <input name="note" value=note aria-invalid=invalid aria-describedby=described/>
            </label>
            {problem}
            <button id="save" type="submit">"Save"</button>
        </form>
    }
}

pub async fn page(request: PageRequest) -> PageResult {
    let Some(login) = login(&request) else {
        return to_sign_in();
    };
    let page = form(&request, &login.user, "", false);
    console(&request, &login, page).into()
}

pub async fn action(request: PageRequest) -> PageResult {
    let Some(login) = login(&request) else {
        return to_sign_in();
    };
    let note = request.form("note").unwrap_or_default().trim().to_owned();
    if note.is_empty() || note.chars().count() > LONGEST {
        let page = form(&request, &login.user, &note, true);
        return PageResult::from(console(&request, &login, page)).status(422);
    }
    if let Some(notes) = request.state::<Notes>() {
        notes.set(&login.user, &note);
    }
    // Redirect after a successful post: a reload does not post again.
    PageResult::Redirect("/settings".to_owned())
}
