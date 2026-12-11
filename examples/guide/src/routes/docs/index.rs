//! `/docs`: the catch-all route does not take the empty path, so the folder
//! has an index page.

use weave::{Metadata, PageRequest, PageResult, view};

pub async fn page(_request: PageRequest) -> PageResult {
    // The form of the title comes from the site: "Docs - Weave guide".
    let metadata = Metadata::new("Docs")
        .description("The docs of the example app.")
        .canonical("/docs");
    let page = view! {
        <h1>"Docs"</h1>
        <p>"Select a page on the left."</p>
    };
    PageResult::from(page).meta(metadata)
}
