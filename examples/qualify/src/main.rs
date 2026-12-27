//! The server of the qualification app.

#[tokio::main]
async fn main() -> std::io::Result<()> {
    weave::serve(qualify::server::server(qualify::server::Options::default())).await
}
