//! The server of the example app.

use weave::{Sessions, SigningKey};

#[tokio::main]
async fn main() -> std::io::Result<()> {
    weave::serve(console::server::server(Sessions::new(SigningKey::random()))).await
}
