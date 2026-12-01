//! `/`: a page that uses a component.

use weave::{PageRequest, View, view};

use crate::components::{Card, CardProps};

pub async fn page(_request: PageRequest) -> View {
    view! {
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
    }
}
