//! The app with its state and its security headers.

use weave::App;

use crate::security::security;
use crate::store::Todos;

/// The app as `main.rs` serves it. The tests use it too.
pub fn server() -> App {
    crate::app()
        .state(Todos::default())
        .security(security())
        .public_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/public"))
}
