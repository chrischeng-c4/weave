//! `/controls`: an island with an SVG icon, a `<textarea>`, a `<select>` and a
//! button that a signal disables.

use weave::{PageRequest, PageResult, view};

use crate::islands::controls::{Controls, ControlsProps};

pub async fn page(_request: PageRequest) -> PageResult {
    PageResult::from(view! {
        <h1>"Controls"</h1>
        <Controls/>
    })
}
