//! The server of the example app.

use std::error::Error;

use weave::{Sessions, SigningKey};

/// The variable with the key of the sessions, as base64 of at least 32 bytes.
const KEY: &str = "CONSOLE_SESSION_KEY";

/// Set it for a try over plain HTTP on your own machine, and nowhere else: the
/// session cookie then goes without `Secure`.
const PLAIN_HTTP: &str = "CONSOLE_PLAIN_HTTP";

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    // Without a key, a random one: its sessions end when the server stops.
    let key = match std::env::var_os(KEY) {
        Some(_) => SigningKey::from_env(KEY)?,
        None => {
            eprintln!("console: {KEY} is not set, so the sessions end with this server");
            SigningKey::random()
        }
    };
    let mut sessions = Sessions::new(key);
    if std::env::var_os(PLAIN_HTTP).is_some_and(|value| value == "1") {
        sessions = sessions.not_secure();
    }
    weave::serve(console::server::server(sessions)).await?;
    Ok(())
}
