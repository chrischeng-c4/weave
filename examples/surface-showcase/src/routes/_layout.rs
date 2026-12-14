//! Root HTML layout shared by all showcase routes.
//!
//! Deliberately emits zero `<script>` tags and zero inline `style` attributes.
//! Pages inject `<SurfaceStyles>` (and optionally `<SurfaceScripts>`) via `<Head>`.

use weave::{View, view};

pub fn layout(page: View) -> View {
    view! {
        <html lang="en">
            <head>
                <meta charset="utf-8"/>
                <meta name="viewport" content="width=device-width, initial-scale=1"/>
                <link rel="icon" href="data:,"/>
            </head>
            <body>
                {page}
            </body>
        </html>
    }
}
