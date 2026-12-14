//! The entry point for a build script.

use std::path::{Path, PathBuf};
use std::{env, fs, process};

use crate::{emit, scan};

/// Writes `weave_app.rs` into `OUT_DIR` for the app that is being built.
///
/// Call it from `build.rs`. On an error it prints the message and stops the build.
pub fn generate() {
    if let Err(error) = run() {
        eprintln!("weave-build: {error}");
        process::exit(1);
    }
}

fn variable(name: &str) -> Result<String, String> {
    env::var(name)
        .map_err(|_| format!("`{name}` is not set; call `generate()` from a build script"))
}

fn run() -> Result<(), String> {
    let root = PathBuf::from(variable("CARGO_MANIFEST_DIR")?);
    let out = PathBuf::from(variable("OUT_DIR")?).join("weave_app.rs");
    let package = variable("CARGO_PKG_NAME")?.replace('-', "_");
    println!("cargo:rerun-if-changed=src");
    let code = generate_to_string(&root, &package)?;
    fs::write(&out, code).map_err(|error| format!("{}: {error}", out.display()))
}

/// The code of `weave_app.rs` for the app in the folder `root`.
///
/// `package` is the name of the browser package: the crate name with `_`.
///
/// # Errors
///
/// Returns a message when a file cannot be read or a name is not valid.
pub fn generate_to_string(root: &Path, package: &str) -> Result<String, String> {
    let routes = scan::routes(&root.join("src/routes"))?;
    let islands = scan::islands(&root.join("src/islands"))?;
    let server = scan::server_fns(&root.join("src"), &routes, &islands)?;
    Ok(emit::app(package, &routes, &islands, &server))
}
