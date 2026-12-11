//! `/`: a page that uses a component and has metadata.

use weave::{Metadata, PageRequest, PageResult, view};

use crate::components::{Card, CardProps};

pub async fn page(_request: PageRequest) -> PageResult {
    // The home page has the name of the site as its whole title.
    let metadata = Metadata::new("Weave guide")
        .title_template("%s")
        .description("An example app of weave.")
        .canonical("/");
    let page = view! {
        <h1>"Weave guide"</h1>
        <Card title="Docs" href="/docs">
            <p>"Pages in a folder with its own layout, and a catch-all route."</p>
        </Card>
        <Card title="Search" href="/search?q=layout">
            <p>"A query parameter, and an island with a text field."</p>
        </Card>
        <Card title="An old link" href="/old">
            <p>"A page that sends the browser to another page."</p>
        </Card>
        <Card title="A page that fails" href="/fail">
            <p>"A page function that returns an error."</p>
        </Card>
    };
    PageResult::from(page).meta(metadata)
}
