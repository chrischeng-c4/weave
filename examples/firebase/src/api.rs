//! The API of the example: one route that asks for an App Check token.

use axum::routing::get;
use axum::{Extension, Router};
use weave_firebase::AppCheckClaims;

use crate::settings::app_check;

/// The routes for `App::merge`. Each route asks for a token.
pub fn router() -> Router {
    let api = Router::new().route("/api/ping", get(ping));
    app_check().protect(api)
}

/// Runs only for a request with a valid token.
async fn ping(Extension(claims): Extension<AppCheckClaims>) -> String {
    format!("pong, app {}", claims.app_id)
}
