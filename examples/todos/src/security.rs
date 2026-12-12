//! The security headers. `server.rs` gives them to the app.

use weave::{Csp, Security};

pub fn security() -> Security {
    // The page has no script and no style of its own in the page, and it
    // takes nothing from another host, so the policy needs no source.
    // A form can only post to the site itself: `form-action 'self'`.
    Security::new().csp(Csp::new().source("form-action", "'self'"))
}
