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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variable_reports_missing_env_var() {
        let err = variable("WEAVE_BUILD_DEFINITELY_UNSET_VAR").unwrap_err();
        assert!(err.contains("WEAVE_BUILD_DEFINITELY_UNSET_VAR"));
    }

    #[test]
    fn run_writes_weave_app_rs_into_out_dir() {
        let base = std::env::temp_dir().join(format!("weave-build-run-{}", std::process::id()));
        let out = base.join("out");
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(base.join("src/routes")).unwrap();
        fs::create_dir_all(&out).unwrap();
        fs::write(base.join("src/routes/index.rs"), "pub fn page() {}\n").unwrap();

        let prev_manifest = env::var_os("CARGO_MANIFEST_DIR");
        let prev_out = env::var_os("OUT_DIR");
        let prev_pkg = env::var_os("CARGO_PKG_NAME");
        // SAFETY: unit test restores all three env vars before returning.
        unsafe {
            env::set_var("CARGO_MANIFEST_DIR", &base);
            env::set_var("OUT_DIR", &out);
            env::set_var("CARGO_PKG_NAME", "my-demo");
        }
        let res = run();
        unsafe {
            match prev_manifest {
                Some(v) => env::set_var("CARGO_MANIFEST_DIR", v),
                None => env::remove_var("CARGO_MANIFEST_DIR"),
            }
            match prev_out {
                Some(v) => env::set_var("OUT_DIR", v),
                None => env::remove_var("OUT_DIR"),
            }
            match prev_pkg {
                Some(v) => env::set_var("CARGO_PKG_NAME", v),
                None => env::remove_var("CARGO_PKG_NAME"),
            }
        }
        res.unwrap();
        let written = fs::read_to_string(out.join("weave_app.rs")).unwrap();
        assert!(written.contains(".package(\"my_demo\")"));
        let _ = fs::remove_dir_all(&base);
    }
}
