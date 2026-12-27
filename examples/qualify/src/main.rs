//! The server of the qualification app.

use qualify::server::{Options, server};

/// The variable with the version of the app (M6).
const VERSION: &str = "QUALIFY_VERSION";

#[tokio::main]
async fn main() -> std::io::Result<()> {
    let options = Options {
        version: std::env::var(VERSION).ok(),
        ..Options::default()
    };
    weave::serve(server(options)).await
}
