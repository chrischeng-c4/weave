//! `/counter`: a page with one island.

use weave::{PageRequest, View, view};

use crate::islands::counter::{Counter, CounterProps};

pub async fn page(_request: PageRequest) -> View {
    view! {
        <h1>"Counter"</h1>
        <p>"Only the button below runs in the browser."</p>
        <Counter initial=3/>
    }
}
