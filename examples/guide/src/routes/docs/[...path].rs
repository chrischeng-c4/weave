//! `/docs/{*path}`: a catch-all route. `path` is the rest of the URL.

use weave::{PageRequest, View, view};

pub async fn page(request: PageRequest) -> View {
    let path = request.param("path").unwrap_or_default().to_owned();
    view! {
        <h1>"Docs: " <span id="doc-path">{path}</span></h1>
        <p>"One route file serves every path below " <code>"/docs/"</code> "."</p>
    }
}
