//! Firebase for a weave app: Google Analytics and App Check.
//!
//! [`Firebase::script`] gives the script that loads the Firebase SDK in the
//! browser. See `docs/adr/0003-firebase-crate.md` in the repository.

mod config;
mod script;

pub use config::{Analytics, AppCheckProvider, Consent, Firebase, FirebaseConfig};
pub use script::SDK_VERSION;
