//! `/list`: hydration, styles, the focus and an input method (M2, M4).

use weave::{PageRequest, View, view};

use crate::islands::list::{List, ListProps};

pub async fn page(_request: PageRequest) -> View {
    view! {
        <main>
            <h1>"List"</h1>
            <List/>
        </main>
    }
}
