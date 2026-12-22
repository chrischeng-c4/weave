//! `/`: the list to approve.

use weave::{PageRequest, View, view};

use crate::islands::approvals::{Approvals, ApprovalsProps};

pub async fn page(_request: PageRequest) -> View {
    view! {
        <h1>"Approvals"</h1>
        <Approvals/>
    }
}
