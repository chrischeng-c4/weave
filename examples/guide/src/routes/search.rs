//! `/search?q=…`: a query parameter, an island and a response header.

use weave::{PageRequest, PageResult, view};

use crate::islands::filter::{Filter, FilterProps};
use crate::islands::new_version::{NewVersion, NewVersionProps};

const TOPICS: [&str; 6] = [
    "Catch-all routes",
    "Components",
    "Error pages",
    "Islands",
    "Nested layouts",
    "Static files",
];

pub async fn page(request: PageRequest) -> PageResult {
    let query = request.query("q").unwrap_or_default().to_owned();
    let topics: Vec<String> = TOPICS.iter().map(|topic| (*topic).to_owned()).collect();
    let shown = query.clone();
    let view = view! {
        <h1>"Search"</h1>
        <p>"The server read the query: " <code id="query">{shown}</code></p>
        <Filter topics=topics initial=query/>
        // Only this page: an island in the layout gives every page the script.
        <NewVersion/>
    };
    // The answer depends on the query, so a cache must not keep it.
    PageResult::from(view).header("cache-control", "no-store")
}
