//! The two Cargo commands of `weave build`: only the release build of the
//! browser half gets the size settings (ADR 0035).
#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;

/// A folder that is removed at the end of the test.
struct Temp(PathBuf);

impl Temp {
    fn new(case: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("weave-sizes-{case}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir(&dir).unwrap();
        Self(dir.canonicalize().unwrap())
    }

    fn write(&self, path: &str, content: &str) {
        let path = self.0.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    /// `weave` without the settings of the machine that runs the test.
    fn weave(&self, cwd: &Path, arguments: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_weave"));
        command
            .current_dir(cwd)
            .env("CARGO_HOME", self.0.join("home"))
            .env_remove("WEAVE_PKG_DIR")
            .args(arguments);
        for (name, _) in std::env::vars_os() {
            let text = name.to_string_lossy();
            if text.starts_with("CARGO_PROFILE_") || text.ends_with("RUSTFLAGS") {
                command.env_remove(&name);
            }
        }
        command
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// An app that is a member of a workspace. Cargo is a stub that records each
/// build and its profile variables.
fn stubbed(case: &str, workspace_manifest: &str) -> Temp {
    let temp = Temp::new(case);
    let app = temp.0.join("app");
    temp.write("Cargo.toml", workspace_manifest);
    temp.write("app/Cargo.toml", "[package]\nname = \"demo-page\"\n");
    let metadata = serde_json::json!({
        "workspace_root": temp.0,
        "target_directory": temp.0.join("target"),
        "packages": [{"name": "demo-page", "manifest_path": app.join("Cargo.toml")}]
    });
    temp.write("metadata.json", &metadata.to_string());
    temp.write(
        "cargo",
        &format!(
            "#!/bin/sh\ncase \"$1\" in\n    metadata) cat '{root}/metadata.json' ;;\n    \
             build|rustc) {{ echo \"$*\"; env | grep '^CARGO_PROFILE_' | sort; echo; }} >> '{root}/builds' ;;\n    \
             *) exit 64 ;;\nesac\n",
            root = temp.0.display()
        ),
    );
    fs::set_permissions(temp.0.join("cargo"), fs::Permissions::from_mode(0o700)).unwrap();
    for profile in ["debug", "release"] {
        temp.write(
            &format!("target/wasm32-unknown-unknown/{profile}/demo_page.wasm"),
            "\0asm\u{1}\0\0\0",
        );
    }
    // `weave dev --no-watch` runs the server after the build.
    for profile in ["debug", "release"] {
        temp.write(&format!("target/{profile}/demo-page"), "#!/bin/sh\n");
        let server = temp.0.join(format!("target/{profile}/demo-page"));
        fs::set_permissions(server, fs::Permissions::from_mode(0o700)).unwrap();
    }
    temp
}

/// The two builds that `weave` ran: for each, the arguments and then the
/// profile variables.
fn builds(temp: &Temp, arguments: &[&str]) -> Vec<Vec<String>> {
    let out = temp
        .weave(&temp.0.join("app"), arguments)
        .env("CARGO", temp.0.join("cargo"))
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    let text = fs::read_to_string(temp.0.join("builds")).unwrap();
    fs::remove_file(temp.0.join("builds")).unwrap();
    text.trim_end()
        .split("\n\n")
        .map(|build| build.lines().map(str::to_owned).collect())
        .collect()
}

const RELEASE: &[&str] = &["build", "--release", "--wasm-opt", "off"];

#[test]
fn only_the_browser_build_of_a_release_gets_the_settings() {
    let temp = stubbed("two", "[workspace]\nmembers = [\"app\"]\n");
    let builds = builds(&temp, RELEASE);
    let [browser, server] = builds.as_slice() else {
        panic!("{builds:?}")
    };
    let manifest = temp.0.join("app/Cargo.toml");
    let manifest = manifest.display();
    assert_eq!(
        browser,
        &[
            format!(
                "rustc --manifest-path {manifest} --release --lib --target wasm32-unknown-unknown \
                 --no-default-features --features hydrate --crate-type cdylib"
            )
            .as_str(),
            "CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1",
            "CARGO_PROFILE_RELEASE_LTO=fat",
            "CARGO_PROFILE_RELEASE_OPT_LEVEL=s",
        ]
    );
    assert_eq!(
        server,
        &[format!("build --manifest-path {manifest} --release")]
    );
}

#[test]
fn a_debug_build_and_weave_dev_get_no_setting() {
    let temp = stubbed("debug", "[workspace]\nmembers = [\"app\"]\n");
    for arguments in [
        &["build"][..],
        &["dev", "--no-watch"],
        &["dev", "--no-watch", "--release"],
    ] {
        for build in builds(&temp, arguments) {
            assert_eq!(build.len(), 1, "{arguments:?}: {build:?}");
            assert!(build[0].starts_with("build "), "{arguments:?}: {build:?}");
        }
    }
}

#[test]
fn the_settings_of_the_workspace_turn_the_small_build_off() {
    let temp = stubbed(
        "off",
        "[workspace]\nmembers = [\"app\"]\n\
         [profile.release]\nopt-level = 3\nlto = false\ncodegen-units = 16\n",
    );
    let builds = builds(&temp, RELEASE);
    assert_eq!(builds[0].len(), 1, "{builds:?}");
    assert!(builds[0][0].starts_with("build "), "{builds:?}");
    assert!(!builds[0][0].contains("--crate-type"), "{builds:?}");
}

/// The last `rustc` line of the browser and of the server of a release build of
/// a small app with the real Cargo. `profile` is its `[profile.release]`.
fn rustc_lines(case: &str, profile: &str) -> (String, String) {
    let temp = Temp::new(case);
    temp.write(
        "Cargo.toml",
        &format!(
            "[package]\nname = \"demo\"\nversion = \"0.0.0\"\nedition = \"2024\"\n\
             [lib]\ncrate-type = [\"cdylib\", \"rlib\"]\n\
             [features]\ndefault = [\"ssr\"]\nssr = []\nhydrate = []\n\
             [profile.release]\n{profile}[workspace]\n"
        ),
    );
    temp.write(
        "src/lib.rs",
        "pub fn double(n: u32) -> u32 {\n    n * 2\n}\n",
    );
    temp.write("src/main.rs", "fn main() {\n    demo::double(1);\n}\n");
    let out = temp
        .weave(&temp.0, RELEASE)
        .env("CARGO_TARGET_DIR", temp.0.join("target"))
        .env("CARGO_TERM_VERBOSE", "true")
        .env("CARGO_TERM_COLOR", "never")
        .output()
        .unwrap();
    let log = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{log}");
    let line = |wanted: &str| {
        log.lines()
            .find(|line| line.contains("--crate-name demo ") && line.contains(wanted))
            .unwrap_or_else(|| panic!("no line with `{wanted}`:\n{log}"))
            .to_owned()
    };
    (
        line("--target wasm32-unknown-unknown"),
        line("--crate-type bin"),
    )
}

/// The real Cargo, because a stub cannot show that LTO runs: Cargo leaves it
/// out without a word when the library also builds an `rlib`.
#[test]
fn cargo_runs_lto_and_the_small_level_for_the_browser_only() {
    let (browser, server) = rustc_lines("real", "");
    for flag in ["-C lto=fat", "-C opt-level=s", "-C codegen-units=1"] {
        assert!(browser.contains(flag), "{flag}: {browser}");
    }
    assert!(server.contains("-C opt-level=3"), "{server}");
    assert!(!server.contains("lto=fat"), "{server}");
    assert!(!server.contains("codegen-units"), "{server}");
}

#[test]
fn a_profile_of_the_app_wins_key_by_key() {
    let (browser, server) = rustc_lines("own", "opt-level = \"z\"\nlto = \"thin\"\n");
    for flag in ["-C opt-level=z", "-C lto=thin", "-C codegen-units=1"] {
        assert!(browser.contains(flag), "{flag}: {browser}");
    }
    // Cargo gives the profile of the app to the server too.
    assert!(server.contains("-C opt-level=z"), "{server}");
    assert!(!server.contains("codegen-units"), "{server}");
}

#[test]
fn the_defaults_of_cargo_turn_the_small_build_off() {
    let (browser, _) = rustc_lines(
        "cargo-defaults",
        "opt-level = 3\nlto = false\ncodegen-units = 16\n",
    );
    assert!(browser.contains("-C opt-level=3"), "{browser}");
    assert!(browser.contains("-C codegen-units=16"), "{browser}");
    assert!(!browser.contains("lto=fat"), "{browser}");
    // The library is built as the app declares it, as without these settings.
    assert!(browser.contains("--crate-type rlib"), "{browser}");
}
