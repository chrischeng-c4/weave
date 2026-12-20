//! The HTML around every page.

use weave::{View, asset, view};

use crate::islands::new_version::{NewVersion, NewVersionProps};

pub fn layout(page: View) -> View {
    view! {
        <html lang="en">
            <head>
                <meta charset="utf-8"/>
                <meta name="viewport" content="width=device-width, initial-scale=1"/>
                <title>"Weave guide"</title>
                <link rel="stylesheet" href=asset("/style.css")/>
            </head>
            <body>
                <nav id="site-nav">
                    <a href="/">"Home"</a>
                    <a href="/docs">"Docs"</a>
                    <a href="/search">"Search"</a>
                </nav>
                <main>{page}</main>
                <NewVersion/>
            </body>
        </html>
    }
}
