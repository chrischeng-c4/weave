//! The static export of an app (ADR 0021).

use std::fmt;
use std::path::Path;

use crate::app::App;

/// Why a static export wrote nothing: each problem, sorted by path.
pub struct ExportError(Vec<String>);

impl ExportError {
    /// One line for each problem.
    pub fn problems(&self) -> &[String] {
        &self.0
    }
}

impl fmt::Display for ExportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "the static export failed: {}", self.0.join("; "))
    }
}

impl fmt::Debug for ExportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl std::error::Error for ExportError {}

impl App {
    /// Writes the pages of the app as files into `dir`.
    ///
    /// # Errors
    ///
    /// Not implemented yet.
    pub async fn export(self, dir: impl AsRef<Path>) -> Result<(), ExportError> {
        let _ = (self, dir.as_ref());
        Err(ExportError(vec!["not implemented".to_owned()]))
    }
}
