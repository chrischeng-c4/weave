//! `/`: a page without an island. The browser gets no script.

use weave::{PageRequest, View, view};

pub async fn page(_request: PageRequest) -> View {
    view! {
        <h1>"Hello, weave"</h1>
        <p>"The server rendered this page. It has no JavaScript."</p>
    }
}
