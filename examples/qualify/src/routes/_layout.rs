//! The HTML around every page.

use weave::{View, asset, view};

pub fn layout(page: View) -> View {
    view! {
        <html lang="en">
            <head>
                <meta charset="utf-8"/>
                <meta name="viewport" content="width=device-width, initial-scale=1"/>
                <title>"Qualify"</title>
                <link rel="icon" href="/icons/app-192.png"/>
                <link rel="stylesheet" href=asset("/style.css")/>
            </head>
            <body>
                <nav><a id="home" href="/">"Start page"</a></nav>
                {page}
            </body>
        </html>
    }
}
