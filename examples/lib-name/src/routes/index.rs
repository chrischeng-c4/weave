//! `/`: one island. Only the browser package of the app makes it work.

use weave::{PageRequest, View, view};

use crate::islands::counter::{Counter, CounterProps};

pub async fn page(_request: PageRequest) -> View {
    view! {
        <h1>"Shop"</h1>
        <Counter initial=3/>
    }
}
