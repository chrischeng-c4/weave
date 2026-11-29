//! The HTTP server of an app.

use std::io;

use crate::app::App;

/// Serves the app until the process stops.
///
/// The address comes from `WEAVE_ADDR`, or is `127.0.0.1:3000`. For TLS,
/// graceful shutdown or other middleware, use [`App::into_router`] and serve
/// the router yourself.
///
/// # Errors
///
/// Returns the error when the address cannot be bound or the server fails.
pub async fn serve(app: App) -> io::Result<()> {
    let address = std::env::var("WEAVE_ADDR").unwrap_or_else(|_| "127.0.0.1:3000".to_owned());
    let listener = tokio::net::TcpListener::bind(&address).await?;
    let address = listener.local_addr()?;
    eprintln!("weave: listening on http://{address}");
    axum::serve(listener, app.into_router()).await
}
