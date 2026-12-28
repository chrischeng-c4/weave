//! The document and shell around every page.
//!
//! The sign-in page keeps its own shell (`login`) without the menu, the user
//! name or the live feed. A signed-out visitor on the 404 page gets a plain
//! `<main>` without the console shell.

use weave::{PageRequest, View, asset, view};

use crate::session::login;
use crate::shell::console;

pub fn layout(page: View, request: &PageRequest) -> View {
    let body = match (request.path(), login(request)) {
        ("/login", _) => page,
        (_, Some(login)) => console(request, &login, page),
        (_, None) => view! { <main>{page}</main> },
    };
    view! {
        <html lang="en">
            <head>
                <meta charset="utf-8"/>
                <meta name="viewport" content="width=device-width, initial-scale=1"/>
                <title>"Console"</title>
                <link rel="stylesheet" href=asset("/style.css")/>
            </head>
            <body>{body}</body>
        </html>
    }
}
