//! The safaridriver process.

use std::ffi::OsString;
use std::path::Path;

use crate::process::Process;

pub(super) async fn launch_with(
    _named: Option<OsString>,
    _ci: Option<OsString>,
    _places: &Path,
    _automation: Option<&str>,
) -> (Process, String) {
    todo!()
}
