//! `/stream`: an event stream and "back" (M3).

use weave::{PageRequest, View, view};

use crate::islands::ticks::{Ticks, TicksProps};

pub async fn page(_request: PageRequest) -> View {
    view! {
        <main>
            <h1>"Stream"</h1>
            <Ticks/>
            <p><a id="other" href="/other">"Other page"</a></p>
        </main>
    }
}
