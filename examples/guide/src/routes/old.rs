//! `/old`: a redirect.

use weave::{PageRequest, PageResult};

pub async fn page(_request: PageRequest) -> PageResult {
    PageResult::Redirect("/docs/intro".to_owned())
}
