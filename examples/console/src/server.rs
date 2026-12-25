//! The app as `main.rs` serves it. The tests use it too.

use weave::{App, Csp, Security, Sessions, Version};

use crate::feed;
use crate::store::Notes;

/// The app, with sessions of this key.
#[must_use]
pub fn server(sessions: Sessions) -> App {
    crate::app()
        .security(Security::new().csp(Csp::new()))
        // After a new deployment, the next click loads a whole page.
        .version(Version::build())
        .sessions(sessions.clone())
        .state(Notes::default())
        .merge(feed::routes(sessions))
}
