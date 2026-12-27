//! `/cookies`: a fake sign-in with the session cookie of weave (M1).

use weave::{PageRequest, PageResult, SessionError, View, view};

use crate::session::{Login, NAME};

pub async fn page(request: PageRequest) -> View {
    let state = match request.session::<Login>() {
        Some(login) => view! {
            <p id="who">"Signed in as " <b>{login.name}</b></p>
            <form method="post" data-weave-reload=true>
                <button id="sign-out" type="submit" name="sign-out" value="yes">"Sign out"</button>
            </form>
        },
        None => view! {
            <p id="who">"Not signed in"</p>
            <form method="post" data-weave-reload=true>
                <button id="sign-in" type="submit">"Sign in"</button>
            </form>
        },
    };
    view! {
        <main>
            <h1>"Cookies"</h1>
            <p>"A fake sign-in, only for testing. It asks for no password."</p>
            {state}
        </main>
    }
}

pub async fn action(request: PageRequest) -> Result<PageResult, SessionError> {
    let next = PageResult::Redirect("/cookies".to_owned());
    if request.form("sign-out").is_some() {
        return Ok(next.cookie(request.end_session()));
    }
    let login = Login {
        name: NAME.to_owned(),
    };
    Ok(next.cookie(request.start_session(&login)?))
}
