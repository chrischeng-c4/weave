//! `/progress`: an island that reads an event stream.

use weave::{PageRequest, View, view};

use crate::islands::progress::{JobProgress, JobProgressProps};

pub async fn page(_request: PageRequest) -> View {
    let url = "/api/progress".to_owned();
    view! {
        <h1>"Live updates"</h1>
        <JobProgress url=url/>
    }
}
