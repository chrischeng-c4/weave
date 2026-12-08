//! The HTML around every page.

use weave::{View, view};

pub fn layout(page: View) -> View {
    view! {
        <html lang="en">
            <head>
                <meta charset="utf-8"/>
                <meta name="viewport" content="width=device-width, initial-scale=1"/>
                <title>"Hello, weave"</title>
            </head>
            <body>
                <nav>
                    <a href="/">"Home"</a>
                    " · "
                    <a href="/blog/first-post">"Blog"</a>
                    " · "
                    <a href="/counter">"Counter"</a>
                </nav>
                <main>{page}</main>
            </body>
        </html>
    }
}
