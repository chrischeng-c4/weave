//! The app as `main.rs` serves it. The tests use it too.

use weave::App;

/// What can differ between a start by a person and one by a test.
#[derive(Clone, Default)]
pub struct Options {
    /// The version of the app. Without it, the version of the build.
    pub version: Option<String>,
    /// A script for the head of `/version`. Only a test gives one.
    pub version_script: Option<&'static str>,
}

/// The app.
#[must_use]
pub fn server(_options: Options) -> App {
    crate::app()
}
