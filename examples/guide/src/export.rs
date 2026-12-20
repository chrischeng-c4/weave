//! What `weave build --static` writes. `main.rs` gives it to the app.

use weave::StaticSite;

/// The pages of the catch-all route that the menu links to.
async fn docs() -> Result<Vec<String>, String> {
    Ok(["/docs/intro", "/docs/routing/catch-all"]
        .map(str::to_owned)
        .to_vec())
}

pub fn static_site() -> StaticSite {
    StaticSite::new().entries(docs).exclude(&[
        // A form with an action, and a session.
        "/account",
        // It returns an error.
        "/fail",
        // A redirect, which a file cannot send.
        "/old",
        // Its island reads an event stream of `App::merge`.
        "/progress",
        // It reads the query of the request.
        "/search",
    ])
}
