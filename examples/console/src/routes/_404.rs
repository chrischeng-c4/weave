//! The page for a path without a page. A signed-in user keeps the shell.

use weave::{Head, HeadProps, PageRequest, View, view};

use crate::session::login;
use crate::shell::console;

pub async fn page(request: PageRequest) -> View {
    let home = request.href("/");
    let page = view! {
        <Head><title>"Not found - Console"</title></Head>
        <h1>"Not found"</h1>
        <p><a href=home>"To the overview"</a></p>
    };
    match login(&request) {
        Some(login) => console(&request, &login, page),
        None => view! { <main>{page}</main> },
    }
}
