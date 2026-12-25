//! The document around every page, also around the sign-in page. It has no
//! menu: see `shell.rs`.

use weave::{View, asset, view};

pub fn layout(page: View) -> View {
    view! {
        <html lang="en">
            <head>
                <meta charset="utf-8"/>
                <meta name="viewport" content="width=device-width, initial-scale=1"/>
                <title>"Console"</title>
                <link rel="stylesheet" href=asset("/style.css")/>
            </head>
            <body>{page}</body>
        </html>
    }
}
