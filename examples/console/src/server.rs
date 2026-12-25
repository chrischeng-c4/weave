//! The app as `main.rs` serves it. The tests use it too.

use weave::{App, Sessions};

/// The app, with sessions of this key.
pub fn server(sessions: Sessions) -> App {
    crate::app().sessions(sessions)
}
