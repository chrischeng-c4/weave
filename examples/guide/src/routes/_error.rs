//! The page for a page function that failed. It does not receive the error:
//! the server writes the error to the standard error stream.

use weave::{PageRequest, View, view};

pub async fn page(_request: PageRequest) -> View {
    view! {
        <h1>"Something went wrong"</h1>
        <p>"The server could not make this page. Try again later."</p>
    }
}
