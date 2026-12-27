//! `/other`: the page to come back from (M3).

use weave::{PageRequest, View, view};

pub async fn page(_request: PageRequest) -> View {
    view! {
        <main>
            <h1 id="other-page">"Other page"</h1>
            <p>"Go back with the gesture of the system."</p>
        </main>
    }
}
