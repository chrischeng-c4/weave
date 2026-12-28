//! The page for a path without a page. `routes/_layout.rs` wraps it in the
//! console shell for a signed-in user.

use weave::{Head, HeadProps, PageRequest, View, view};

pub async fn page(request: PageRequest) -> View {
    let home = request.href("/");
    view! {
        <Head><title>"Not found - Console"</title></Head>
        <h1>"Not found"</h1>
        <p><a href=home>"To the overview"</a></p>
    }
}
