//! Who is signed in.
//!
//! The shell checks nothing. So each page and each action of the console asks
//! [`login`] first, and so does the route of the feed. A `#[server]` function
//! or another merged route would have to do the same.

use serde::{Deserialize, Serialize};
use weave::{PageRequest, PageResult};

/// The value of the session.
#[derive(Serialize, Deserialize)]
pub struct Login {
    pub user: String,
}

/// The user of the request.
#[must_use]
pub fn login(request: &PageRequest) -> Option<Login> {
    request.session()
}

/// The answer for a request without a user. It is a redirect, also for a post:
/// the answer to a form without one goes into the shell that the browser has.
#[must_use]
pub fn to_sign_in() -> PageResult {
    PageResult::Redirect("/login".to_owned())
}

/// **Replace this with your own check of a user,** with a password hash. These
/// two accounts are for a try on your machine.
#[must_use]
pub fn check(user: &str, password: &str) -> Option<Login> {
    let known = matches!(user, "ada" | "ben") && password == "demo";
    known.then(|| Login {
        user: user.to_owned(),
    })
}
