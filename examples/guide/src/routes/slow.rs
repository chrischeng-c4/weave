//! `/slow`: a part of the page arrives after the rest (`<Suspense>`).

use std::time::Duration;

use weave::{PageRequest, Suspense, SuspenseProps, View, view};

/// Stands for a slow query.
async fn slow_part() -> View {
    tokio::time::sleep(Duration::from_secs(1)).await;
    view! { <p>"The slow part is here."</p> }
}

pub async fn page(_request: PageRequest) -> View {
    view! {
        <h1>"Streaming"</h1>
        <p>"This text does not wait."</p>
        <Suspense fallback="Loading the slow part…" content={slow_part()}/>
    }
}
