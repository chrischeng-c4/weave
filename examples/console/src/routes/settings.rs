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
    let owner = user.to_owned();
    view! {
        <Head><title>"Settings - Console"</title></Head>
        <h1>"Settings"</h1>
        {saved}
        <form method="post">
            // Who was shown this form: see `action`.
            <input type="hidden" name="user" value=owner/>
            <label>
                "Note "
                <input
                    name="note"
                    value=note
                    autocomplete="off"
                    aria-invalid=invalid
                    aria-describedby=described
                />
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
    // Another tab can have signed in another user since the form was shown.
    // Nothing is saved then. The redirect loads the shell of the new user,
    // and an answer without one would go into the old shell.
    if request.form("user") != Some(login.user.as_str()) {
        return PageResult::Redirect("/settings".to_owned());
    }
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
