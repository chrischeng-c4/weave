//! The key of the sessions. `main.rs` gives it to the app.

use weave::{KeyError, Sessions, SigningKey};

/// The variable with the key, as base64 of at least 32 bytes.
const VARIABLE: &str = "GUIDE_SESSION_KEY";

/// The key of `GUIDE_SESSION_KEY`, or a random one for a try on your machine:
/// its sessions end when the server stops.
pub fn sessions() -> Result<Sessions, KeyError> {
    let key = match std::env::var_os(VARIABLE) {
        Some(_) => SigningKey::from_env(VARIABLE)?,
        None => SigningKey::random(),
    };
    Ok(Sessions::new(key))
}
