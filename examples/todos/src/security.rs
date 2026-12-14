//! The security headers. `server.rs` gives them to the app.

use weave::{Csp, Security};

pub fn security() -> Security {
    // Weave hashes its own progressive form enhancement script automatically.
    // A form can only post to the site itself: `form-action 'self'`.
    Security::new().csp(Csp::new().source("form-action", "'self'"))
}
