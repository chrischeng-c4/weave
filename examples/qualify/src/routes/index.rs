//! `/`: a link to each page.

use weave::{PageRequest, View, view};

pub async fn page(_request: PageRequest) -> View {
    view! { <h1>"Qualify"</h1> }
}
