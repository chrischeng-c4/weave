//! The server of the example app.

#[tokio::main]
async fn main() -> std::io::Result<()> {
    let app = guide::app()
        .site(guide::site::site())
        .security(guide::security::security())
        .merge(guide::progress::routes());
    weave::serve(app).await
}
