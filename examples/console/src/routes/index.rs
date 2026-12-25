//! `/`: the overview.

use weave::{Head, HeadProps, PageRequest, PageResult, view};

use crate::session::{login, to_sign_in};
use crate::shell::console;

pub async fn page(request: PageRequest) -> PageResult {
    let Some(login) = login(&request) else {
        return to_sign_in();
    };
    let page = view! {
        <Head><title>"Overview - Console"</title></Head>
        <h1>"Overview"</h1>
        <p>"Change the page with the menu. The live feed goes on."</p>
    };
    console(&request, &login, page).into()
}
