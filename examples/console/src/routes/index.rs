//! `/`: the overview.

use weave::{Head, HeadProps, PageRequest, PageResult, view};

use crate::session::{login, to_sign_in};

pub async fn page(request: PageRequest) -> PageResult {
    if login(&request).is_none() {
        return to_sign_in();
    }
    view! {
        <Head><title>"Overview - Console"</title></Head>
        <h1>"Overview"</h1>
        <p>"Change the page with the menu. The live feed goes on."</p>
    }
    .into()
}
