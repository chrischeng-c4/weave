//! `/`: the tests add the routes that they use.

use weave::{PageRequest, View, view};

pub async fn page(_request: PageRequest) -> View {
    view! { <p>"The tests add their own routes."</p> }
}
