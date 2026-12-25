//! `/reports`: a part of the page arrives after the rest (`<Suspense>`).

use std::time::Duration;

use weave::{Head, HeadProps, PageRequest, PageResult, Suspense, SuspenseProps, View, view};

use crate::session::{login, to_sign_in};
use crate::shell::console;

/// Stands for a slow query. It gets the user from the page, which checked the
/// session.
async fn report(user: String) -> View {
    tokio::time::sleep(Duration::from_secs(1)).await;
    view! { <p id="report">"Report of " {user} ": all is well."</p> }
}

pub async fn page(request: PageRequest) -> PageResult {
    let Some(login) = login(&request) else {
        return to_sign_in();
    };
    let content = report(login.user.clone());
    let page = view! {
        <Head><title>"Reports - Console"</title></Head>
        <h1>"Reports"</h1>
        <Suspense fallback={view! { <p id="loading">"Loading the report…"</p> }} content={content}/>
    };
    console(&request, &login, page).into()
}
