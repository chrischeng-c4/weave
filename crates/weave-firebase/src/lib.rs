//! Firebase for a weave app: Google Analytics, App Check and Auth.
//!
//! - [`Firebase::script`] gives the script that loads the Firebase SDK in the
//!   browser.
//! - With the feature `ssr`, `AppCheck` checks App Check tokens and
//!   `FirebaseAuth` checks Firebase Auth ID tokens on axum routes.
//! - In an island, [`get_with_app_check`] sends a request with the token.
//!
//! See `docs/adr/0003-firebase-crate.md` and `docs/adr/0015-firebase-auth.md`
//! in the repository.

#[cfg(feature = "ssr")]
mod app_check;
#[cfg(feature = "ssr")]
mod auth;
mod browser;
mod config;
#[cfg(feature = "ssr")]
mod keys;
#[cfg(feature = "ssr")]
mod protect;
mod script;

#[cfg(feature = "ssr")]
pub use app_check::{AppCheck, AppCheckClaims, AppCheckError};
#[cfg(feature = "ssr")]
pub use auth::{AuthError, FirebaseAuth, FirebaseAuthClaims};
pub use browser::{Reply, TokenError, app_check_token, get_with_app_check, spawn_local};
pub use config::{Analytics, AppCheckProvider, Consent, Firebase, FirebaseConfig, HEADER};
pub use script::SDK_VERSION;
