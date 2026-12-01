//! `/search?q=…`: a query parameter and an island.

use weave::{PageRequest, View, view};

use crate::islands::filter::{Filter, FilterProps};

const TOPICS: [&str; 6] = [
    "Catch-all routes",
    "Components",
    "Error pages",
    "Islands",
    "Nested layouts",
    "Static files",
];

pub async fn page(request: PageRequest) -> View {
    let query = request.query("q").unwrap_or_default().to_owned();
    let topics: Vec<String> = TOPICS.iter().map(|topic| (*topic).to_owned()).collect();
    let shown = query.clone();
    view! {
        <h1>"Search"</h1>
        <p>"The server read the query: " <code id="query">{shown}</code></p>
        <Filter topics=topics initial=query/>
    }
}
