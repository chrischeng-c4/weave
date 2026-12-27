//! The build of an app: the browser package first, then the server.

use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result, bail};
use wasm_bindgen_cli_support::Bindgen;

use crate::optimize::{WasmOpt, optimize};
use crate::package::{Staging, remove_manifest};
use crate::profile::{self, Settings};
use crate::project::{Project, cargo};
use crate::size::{self, Size};

fn run(mut command: Command, what: &str) -> Result<()> {
    let status = command
        .status()
        .with_context(|| format!("cannot run Cargo for {what}"))?;
    if !status.success() {
        bail!("the build of {what} failed");
    }
    Ok(())
}

fn cargo_command(project: &Project, subcommand: &str) -> Command {
    let mut command = cargo();
    command
        .arg(subcommand)
        .arg("--manifest-path")
        .arg(&project.manifest_path);
    if project.release {
        command.arg("--release");
    }
    if project.locked {
        command.arg("--locked");
    }
    command
}

/// What a build does with the browser package.
#[derive(Clone, Copy)]
pub(crate) enum Mode {
    /// `weave dev`: the plain names, without a manifest.
    Dev,
    /// `weave build`: a folder with the hash of its content (ADR 0017).
    Release(WasmOpt),
}

/// Builds the app. With `--release`, returns the raw and Brotli level 11 size
/// of the WebAssembly file in the published package (ADR 0039).
pub(crate) fn build(project: &Project, mode: Mode) -> Result<Option<Size>> {
    let out = project.package_dir();
    if let Mode::Dev = mode {
        // A server must not use the package of an older build.
        drop(remove_manifest(&out)?);
    }

    // 1. The library for the browser: only the islands. A release build also
    // gets the size settings that the app does not have (ADR 0035).
    let size = match mode {
        Mode::Release(_) if project.release => {
            let cwd = std::env::current_dir().context("cannot find the current folder")?;
            let vars: Vec<_> = std::env::vars_os().collect();
            profile::settings(&project.workspace_root, &cwd, &vars)?
        }
        _ => Settings::default(),
    };
    // Before Cargo runs: a library that cannot give a WebAssembly file stops here.
    project.check_library(size.cdylib_only)?;
    if let Some(note) = size.note {
        eprintln!("weave: {note}");
    }
    // `cargo rustc` can leave out the `rlib`, with which Cargo runs no LTO.
    let subcommand = if size.cdylib_only { "rustc" } else { "build" };
    let mut browser = cargo_command(project, subcommand);
    browser.envs(size.env);
    browser.args([
        "--lib",
        "--target",
        "wasm32-unknown-unknown",
        "--no-default-features",
        "--features",
        "hydrate",
    ]);
    if size.cdylib_only {
        browser.args(["--crate-type", "cdylib"]);
    }
    run(browser, "the browser package")?;

    // 2. The JavaScript glue, and 3. the server with the default features of the app.
    let package = project.package();
    match mode {
        Mode::Dev => {
            // A build can have published while Cargo ran.
            let lock = remove_manifest(&out)?;
            bindgen(project, &out)?;
            // Not while Cargo runs, and not while the server of `dev` runs.
            drop(lock);
            run(cargo_command(project, "build"), "the server")?;
            Ok(None)
        }
        Mode::Release(wasm_opt) => {
            let staging = Staging::new(out)?;
            bindgen(project, staging.dir())?;
            let size = if project.release {
                let wasm = staging.dir().join(format!("{package}_bg.wasm"));
                optimize(&wasm, wasm_opt)?;
                Some(size::compress_package(staging.dir(), &wasm)?)
            } else {
                None
            };
            run(cargo_command(project, "build"), "the server")?;
            // Last, so that a failed build leaves the old package in use.
            let _folder = staging.publish(&package)?;
            Ok(size)
        }
    }
}

/// Writes `<package>.js` and `<package>_bg.wasm` into `out`.
fn bindgen(project: &Project, out: &Path) -> Result<()> {
    let wasm = project.wasm_file();
    Bindgen::new()
        .input_path(&wasm)
        .web(true)
        .context("cannot select the web target of wasm-bindgen")?
        .out_name(&project.package())
        .typescript(false)
        .generate(out)
        .with_context(|| format!("wasm-bindgen failed for {}", wasm.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::process::Command;

    use super::{cargo_command, run};
    use crate::project::Project;

    #[test]
    fn run_checks_exit_status_and_missing_binary() {
        assert!(run(Command::new("true"), "ok").is_ok());
        let err = run(Command::new("false"), "failing").unwrap_err();
        assert!(err.to_string().contains("the build of failing failed"));
        let err = run(Command::new("/no/such/weave-cargo-bin"), "missing").unwrap_err();
        assert!(err.to_string().contains("cannot run Cargo for missing"));
    }

    #[test]
    fn cargo_build_applies_release_and_locked_flags() {
        let project = Project {
            manifest_path: PathBuf::from("/app/Cargo.toml"),
            name: "demo".into(),
            library: None,
            binary: None,
            workspace_root: PathBuf::from("/app"),
            target_dir: PathBuf::from("/tmp/out"),
            release: true,
            locked: true,
        };
        let cmd = cargo_command(&project, "build");
        let args: Vec<_> = cmd
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert!(args.contains(&"build".to_owned()));
        assert!(args.contains(&"--release".to_owned()));
        assert!(args.contains(&"--locked".to_owned()));
    }
}
