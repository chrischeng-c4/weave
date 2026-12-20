//! `/account`: sign in and sign out with a session.
//!
//! **A real app must check who the user is,** for example with a password,
//! before it calls `start_session`. This demo takes any name.

use serde::{Deserialize, Serialize};
use weave::{PageRequest, PageResult, SessionError, View, view};

#[derive(Serialize, Deserialize)]
struct Login {
    user: String,
}

pub async fn page(request: PageRequest) -> View {
    let again = request.href("/account?again=1");
    let content = match request.session::<Login>() {
        Some(login) => view! {
            <p id="who">"Signed in as " {login.user}</p>
            <p><a id="again" href=again>"Show this page again"</a></p>
            <form method="post">
                <button id="sign-out" type="submit" name="do" value="out">"Sign out"</button>
            </form>
        },
        None => view! {
            <form method="post">
                <label>"Name " <input name="user" required=true maxlength="40"/></label>
                <button id="sign-in" type="submit">"Sign in"</button>
            </form>
        },
    };
    view! {
        <h1>"Account"</h1>
        <p>"A demo: it takes any name, without a password."</p>
        {content}
    }
}

pub async fn action(request: PageRequest) -> Result<PageResult, SessionError> {
    let back = PageResult::Redirect("/account".to_owned());
    if request.form("do") == Some("out") {
        return Ok(back.cookie(request.end_session()));
    }
    let user = request.form("user").unwrap_or_default().trim().to_owned();
    if user.is_empty() {
        return Ok(back);
    }
    // A real app checks the password here.
    Ok(back.cookie(request.start_session(&Login { user })?))
}
