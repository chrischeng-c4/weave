//! `/canvas`: an island that draws on a `<canvas>` through the mount hook.

use weave::{PageRequest, PageResult, view};

use crate::islands::canvas_demo::{CanvasDemo, CanvasDemoProps};

pub async fn page(_request: PageRequest) -> PageResult {
    PageResult::from(view! {
        <h1>"Canvas"</h1>
        <CanvasDemo label="The island draws this canvas in the browser.".to_owned()/>
    })
}
