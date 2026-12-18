//! Exercise CLI dispatch, packaging and the server process as one invocation.
#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

struct Demo(PathBuf);

impl Demo {
    fn new(case: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("weave-dev-{case}-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let dir = dir.canonicalize().unwrap();
        fs::create_dir_all(dir.join("target/debug")).unwrap();
        fs::create_dir_all(dir.join("target/wasm32-unknown-unknown/debug")).unwrap();
        // Stub only Cargo. The CLI still runs wasm-bindgen on a valid empty module.
        fs::write(dir.join("Cargo.toml"), "[package]").unwrap();
        let metadata = serde_json::json!({
            "target_directory": dir.join("target"),
            "packages": [{"name": "demo-page", "manifest_path": dir.join("Cargo.toml")}]
        });
        fs::write(dir.join("metadata.json"), metadata.to_string()).unwrap();
        executable(
            &dir.join("cargo"),
            r#"#!/bin/sh
case "$1" in
    metadata) cat metadata.json ;;
    build) echo "$@" >> builds ;;
    *) exit 64 ;;
esac
"#,
        );
        fs::write(
            dir.join("target/wasm32-unknown-unknown/debug/demo_page.wasm"),
            b"\0asm\x01\0\0\0",
        )
        .unwrap();
        Self(dir)
    }

    fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_weave"));
        command
            .current_dir(&self.0)
            .env("CARGO", self.0.join("cargo"))
            .env_remove("WEAVE_PUBLIC_DIR")
            .env_remove("WEAVE_PKG_DIR")
            .env_remove("WEAVE_DEV_BUILD");
        command
    }

    fn server(&self) -> PathBuf {
        self.0.join("target/debug/demo-page")
    }
}

impl Drop for Demo {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn executable(path: &Path, script: &str) {
    fs::write(path, script).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
}

#[test]
fn no_watch_builds_both_targets_and_preserves_explicit_public_paths() {
    let demo = Demo::new("once");
    executable(
        &demo.server(),
        r#"#!/bin/sh
test -f "$WEAVE_PKG_DIR/demo_page.js" || exit 11
test -f "$WEAVE_PKG_DIR/demo_page_bg.wasm" || exit 12
test -z "$WEAVE_DEV_BUILD" || exit 13
printf '%s' "$WEAVE_PUBLIC_DIR"
"#,
    );
    for public in [None, Some("custom public")] {
        let mut command = demo.command();
        if let Some(path) = public {
            command.env("WEAVE_PUBLIC_DIR", path);
        }
        let out = command
            .args(["dev", "--no-watch", "--locked"])
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        let expected = public
            .map(PathBuf::from)
            .unwrap_or_else(|| demo.0.join("public"));
        assert_eq!(out.stdout, expected.as_os_str().as_encoded_bytes());
    }
    let builds = fs::read_to_string(demo.0.join("builds")).unwrap();
    let lines = builds.lines().collect::<Vec<_>>();
    assert_eq!(lines.len(), 4);
    for pair in lines.as_chunks::<2>().0 {
        assert!(pair[0].ends_with("--locked --lib --target wasm32-unknown-unknown --no-default-features --features hydrate"));
        assert!(pair[1].ends_with("--locked"));
    }
}

#[test]
fn no_watch_distinguishes_launch_errors_from_a_failed_server() {
    let demo = Demo::new("exit");
    let run = || demo.command().args(["dev", "--no-watch"]).output().unwrap();
    let missing = run();
    assert!(!missing.status.success());
    assert!(String::from_utf8_lossy(&missing.stderr).contains("cannot run"));
    executable(&demo.server(), "#!/bin/sh\nexit 7\n");
    let failed = run();
    assert!(!failed.status.success());
    let error = String::from_utf8_lossy(&failed.stderr);
    assert!(
        error.contains("the server stopped") && error.contains('7'),
        "{error}"
    );
}

#[test]
fn a_missing_watch_path_is_reported_before_building() {
    let demo = Demo::new("watch");
    let out = demo
        .command()
        .args(["dev", "--watch", "absent"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    let error = String::from_utf8_lossy(&out.stderr);
    assert!(error.contains("cannot watch absent"), "{error}");
    assert!(!demo.0.join("builds").exists());
}

#[test]
fn an_invalid_manifest_reports_cargo_metadata_errors() {
    let demo = Demo::new("manifest");
    // No CARGO override. Exercise the same fallback as a user invoking weave directly.
    let out = demo
        .command()
        .env_remove("CARGO")
        .arg("build")
        .output()
        .unwrap();
    assert!(!out.status.success());
    let error = String::from_utf8_lossy(&out.stderr);
    assert!(
        error.contains("cargo metadata") && error.contains("Cargo.toml"),
        "{error}"
    );
}

#[test]
fn bundle_failures_name_the_output_folder_or_invalid_wasm() {
    let demo = Demo::new("bundle");
    let run = || demo.command().arg("build").output().unwrap();
    let blocker = demo.0.join("target/weave");
    fs::write(&blocker, "not a directory").unwrap();
    let out = run();
    assert!(!out.status.success());
    let error = String::from_utf8_lossy(&out.stderr);
    assert!(
        error.contains("cannot make") && error.contains("pkg"),
        "{error}"
    );
    fs::remove_file(blocker).unwrap();
    fs::write(
        demo.0
            .join("target/wasm32-unknown-unknown/debug/demo_page.wasm"),
        b"broken",
    )
    .unwrap();
    let out = run();
    assert!(!out.status.success());
    let error = String::from_utf8_lossy(&out.stderr);
    assert!(
        error.contains("wasm-bindgen failed") && error.contains("demo_page.wasm"),
        "{error}"
    );
    assert_eq!(
        fs::read_to_string(demo.0.join("builds"))
            .unwrap()
            .lines()
            .count(),
        2
    );
}
