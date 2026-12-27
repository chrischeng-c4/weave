//! The fake sign-in of `/cookies`. There is no check of a user: it is only for
//! a test of the session cookie.

use serde::{Deserialize, Serialize};

/// The value of the session.
#[derive(Serialize, Deserialize)]
pub struct Login {
    pub name: String,
}

/// Who "Sign in" signs in.
pub const NAME: &str = "Ada";
