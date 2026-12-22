//! The server of the example app.

#[tokio::main]
async fn main() -> std::io::Result<()> {
    weave::serve(approvals::server::server()).await
}
