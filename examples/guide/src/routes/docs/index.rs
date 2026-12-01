//! `/docs`: the catch-all route does not take the empty path, so the folder
//! has an index page.

use weave::{PageRequest, View, view};

pub async fn page(_request: PageRequest) -> View {
    view! {
        <h1>"Docs"</h1>
        <p>"Select a page on the left."</p>
    }
}
