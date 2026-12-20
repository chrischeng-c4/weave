//! The server of the example app.

#[tokio::main]
async fn main() -> std::io::Result<()> {
    let sessions = guide::sessions::sessions().map_err(std::io::Error::other)?;
    let app = guide::app()
        .site(guide::site::site())
        .static_site(guide::export::static_site())
        .security(guide::security::security())
        .sessions(sessions)
        .merge(guide::progress::routes());
    weave::serve(app).await
}
