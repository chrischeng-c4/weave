//! Firebase for a weave app: Google Analytics and App Check.
//!
//! [`Firebase::script`] gives the script that loads the Firebase SDK in the
//! browser. With the feature `ssr`, `AppCheck` checks App Check tokens on axum
//! routes. See `docs/adr/0003-firebase-crate.md` in the repository.

#[cfg(feature = "ssr")]
mod app_check;
mod config;
#[cfg(feature = "ssr")]
mod keys;
#[cfg(feature = "ssr")]
mod protect;
mod script;

#[cfg(feature = "ssr")]
pub use app_check::{AppCheck, AppCheckClaims, AppCheckError, HEADER};
pub use config::{Analytics, AppCheckProvider, Consent, Firebase, FirebaseConfig};
pub use script::SDK_VERSION;
