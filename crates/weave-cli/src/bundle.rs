//! The build of an app: the browser package first, then the server.

use std::process::Command;

use anyhow::{Context, Result, bail};
use wasm_bindgen_cli_support::Bindgen;

use crate::project::{Project, cargo};

fn run(mut command: Command, what: &str) -> Result<()> {
    let status = command
        .status()
        .with_context(|| format!("cannot run Cargo for {what}"))?;
    if !status.success() {
        bail!("the build of {what} failed");
    }
    Ok(())
}

fn cargo_build(project: &Project) -> Command {
    let mut command = cargo();
    command
        .arg("build")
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

pub(crate) fn build(project: &Project) -> Result<()> {
    // 1. The library for the browser: only the islands.
    let mut browser = cargo_build(project);
    browser.args([
        "--lib",
        "--target",
        "wasm32-unknown-unknown",
        "--no-default-features",
        "--features",
        "hydrate",
    ]);
    run(browser, "the browser package")?;

    // 2. The JavaScript glue. The server sends `<package>.js` and `<package>_bg.wasm`.
    let wasm = project.wasm_file();
    let out = project.package_dir();
    std::fs::create_dir_all(&out).with_context(|| format!("cannot make {}", out.display()))?;
    Bindgen::new()
        .input_path(&wasm)
        .web(true)
        .context("cannot select the web target of wasm-bindgen")?
        .out_name(&project.package())
        .typescript(false)
        .generate(&out)
        .with_context(|| format!("wasm-bindgen failed for {}", wasm.display()))?;

    // 3. The server, with the default features of the app.
    run(cargo_build(project), "the server")
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::process::Command;

    use super::{cargo_build, run};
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
            target_dir: PathBuf::from("/tmp/out"),
            release: true,
            locked: true,
        };
        let cmd = cargo_build(&project);
        let args: Vec<_> = cmd
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert!(args.contains(&"build".to_owned()));
        assert!(args.contains(&"--release".to_owned()));
        assert!(args.contains(&"--locked".to_owned()));
    }
}
