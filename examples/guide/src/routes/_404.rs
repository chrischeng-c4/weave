//! The page for a path that has no page and no static file.

use weave::{PageRequest, View, view};

pub async fn page(request: PageRequest) -> View {
    let path = request.path().to_owned();
    view! {
        <h1>"Page not found"</h1>
        <p>"There is no page at " <code>{path}</code> "."</p>
    }
}
