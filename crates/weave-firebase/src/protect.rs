//! The axum layer that asks for an App Check token.

use axum::Router;
use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::middleware::{Next, from_fn_with_state};
use axum::response::{IntoResponse, Response};

use crate::app_check::AppCheck;
use crate::config::HEADER;

impl AppCheck {
    /// Makes each route of `router` ask for a valid App Check token in the
    /// header [`crate::HEADER`]. Give the result to `App::merge`.
    ///
    /// A request without a valid token gets the status 401 and no reason. The
    /// reason goes to the standard error stream. A handler of a protected
    /// route reads the claims with `Extension<AppCheckClaims>`.
    ///
    /// Only the token decides. No other request header turns the check off.
    ///
    /// Protect API routes, not pages: the browser cannot send a header when
    /// it opens a page.
    ///
    /// # Panics
    ///
    /// When `router` has no route. That is the rule of `Router::route_layer`.
    pub fn protect(&self, router: Router) -> Router {
        router.route_layer(from_fn_with_state(self.clone(), check))
    }
}

async fn check(State(app_check): State<AppCheck>, mut request: Request, next: Next) -> Response {
    let token = request
        .headers()
        .get(HEADER)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    let Some(token) = token else {
        return refuse(&request, "the request has no token");
    };
    match app_check.verify(&token).await {
        Ok(claims) => {
            request.extensions_mut().insert(claims);
            next.run(request).await
        }
        Err(error) => refuse(&request, &error.to_string()),
    }
}

/// The answer to a request without a valid token. The body has no reason, so
/// a client learns nothing about the check.
fn refuse(request: &Request, reason: &str) -> Response {
    eprintln!(
        "weave-firebase: App Check refused {} {}: {reason}",
        request.method(),
        request.uri().path()
    );
    StatusCode::UNAUTHORIZED.into_response()
}
