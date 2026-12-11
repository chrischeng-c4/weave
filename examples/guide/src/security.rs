//! The security headers. `main.rs` gives them to the app.

use weave::{Csp, Security};

pub fn security() -> Security {
    // The guide has no script and no style of its own in a page, and it takes
    // nothing from another host, so the policy needs no source.
    Security::new().csp(Csp::new())
}
