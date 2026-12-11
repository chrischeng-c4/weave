//! The server of the example app.

#[tokio::main]
async fn main() -> std::io::Result<()> {
    let app = guide::app()
        .site(guide::site::site())
        .security(guide::security::security());
    weave::serve(app).await
}
