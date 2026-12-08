//! `/fail`: a page function that returns an error. The browser gets the page
//! of `_error.rs` with the status 500, and not the message.

use weave::{PageRequest, View};

pub async fn page(_request: PageRequest) -> Result<View, String> {
    Err("the notes file is missing".to_owned())
}
