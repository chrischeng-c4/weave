//! The HTML around every page.

use weave::{View, asset, view};

pub fn layout(page: View) -> View {
    view! {
        <html lang="en">
            <head>
                <meta charset="utf-8"/>
                <meta name="viewport" content="width=device-width, initial-scale=1"/>
                <title>"Approvals"</title>
                <link rel="stylesheet" href=asset("/style.css")/>
            </head>
            <body>
                <main>{page}</main>
            </body>
        </html>
    }
}
