//! Strict default security headers and CSP with zero extra sources.

use weave::{Csp, Security};

pub fn security() -> Security {
    Security::new().csp(Csp::new())
}
