//! `/docs/{*path}`: a catch-all route. `path` is the rest of the URL.

use weave::{Head, HeadProps, PageRequest, View, view};

pub async fn page(request: PageRequest) -> View {
    let path = request.param("path").unwrap_or_default().to_owned();
    let title = format!("{path} - Weave guide");
    let description = format!("The page {path} of the docs.");
    let canonical = format!("/docs/{path}");
    view! {
        // These go into the `<head>` of the root layout. The title replaces
        // the titles of the two layouts.
        <Head>
            <title>{title}</title>
            <meta name="description" content=description/>
            <link rel="canonical" href=canonical/>
        </Head>
        <h1>"Docs: " <span id="doc-path">{path}</span></h1>
        <p>"One route file serves every path below " <code>"/docs/"</code> "."</p>
    }
}
