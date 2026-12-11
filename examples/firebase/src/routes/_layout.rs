//! The HTML around every page. The Firebase script is at the end of the body.

use weave::{View, view};

use crate::settings::firebase;

pub fn layout(page: View) -> View {
    view! {
        <html lang="en">
            <head>
                <meta charset="utf-8"/>
                <meta name="viewport" content="width=device-width, initial-scale=1"/>
                <title>"Firebase, weave"</title>
            </head>
            <body>
                <main>{page}</main>
                {firebase().script()}
            </body>
        </html>
    }
}
