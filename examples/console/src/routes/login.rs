//! `/login`: sign in and sign out. **Its shell has a name of its own,** so the
//! console never gets into this page, and this page never into the console.

use weave::{Head, HeadProps, PageRequest, PageResult, SessionError, View, view};

use crate::session::{check, login};

fn form(user: &str, failed: bool) -> View {
    let problem = failed.then(|| {
        view! { <p id="sign-in-error" role="alert">"That name and password do not fit."</p> }
    });
    let user = user.to_owned();
    view! {
        <Head><title>"Sign in - Console"</title></Head>
        <main data-weave-shell="login">
            <h1>"Sign in"</h1>
            <p>"A demo: the users are ada and ben, with the password demo."</p>
            <form method="post">
                <label>"Name " <input name="user" value=user autocomplete="off"/></label>
                <label>
                    "Password "
                    <input name="password" type="password" autocomplete="current-password"/>
                </label>
                {problem}
                <button id="sign-in" type="submit">"Sign in"</button>
            </form>
        </main>
    }
}

pub async fn page(request: PageRequest) -> PageResult {
    if login(&request).is_some() {
        return PageResult::Redirect("/".to_owned());
    }
    // The browser must not keep this page, and `autocomplete="off"` of the name
    // field stops it from filling the field again: Back after a sign-out would
    // show what the user before had typed.
    PageResult::from(form("", false)).header("cache-control", "no-store")
}

pub async fn action(request: PageRequest) -> Result<PageResult, SessionError> {
    // Both ways end with a redirect, so the browser loads the next shell.
    if request.form("sign-out").is_some() {
        let next = PageResult::Redirect("/login".to_owned());
        return Ok(next.cookie(request.end_session()));
    }
    let user = request.form("user").unwrap_or_default().trim();
    let password = request.form("password").unwrap_or_default();
    let Some(login) = check(user, password) else {
        return Ok(PageResult::from(form(user, true)).status(422));
    };
    let next = PageResult::Redirect("/".to_owned());
    Ok(next.cookie(request.start_session(&login)?))
}
