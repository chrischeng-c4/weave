//! Exercise CLI dispatch, packaging and the server process as one invocation.
#![cfg(unix)]

use std::fs;
use std::io::{BufRead as _, BufReader};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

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

// The package with a content hash and `wasm-opt` (ADR 0017).

const CARGO_WITH_FAILING_SERVER: &str = r#"#!/bin/sh
case "$1" in
    metadata) /bin/cat metadata.json ;;
    build|rustc)
        case "$*" in
            *--lib*) ;;
            *) test ! -e fail-server || exit 1 ;;
        esac ;;
    *) exit 64 ;;
esac
"#;

/// Appends the text of `marker` to the input, so a test can change the content.
const WASM_OPT: &str = r#"#!/bin/sh
echo "$@" >> wasm-opt-args
while [ $# -gt 0 ]; do
    case "$1" in
        -o) out="$2"; shift ;;
        -*) ;;
        *) in="$1" ;;
    esac
    shift
done
/bin/cat "$in" marker > "$out"
"#;

impl Demo {
    /// A demo for `weave build --release` whose `PATH` has only its own `bin`.
    fn release(case: &str) -> Self {
        let demo = Self::new(case);
        executable(&demo.0.join("cargo"), CARGO_WITH_FAILING_SERVER);
        let release = demo.0.join("target/wasm32-unknown-unknown/release");
        fs::create_dir_all(&release).unwrap();
        fs::write(release.join("demo_page.wasm"), b"\0asm\x01\0\0\0").unwrap();
        fs::create_dir(demo.0.join("bin")).unwrap();
        fs::write(demo.0.join("marker"), "one").unwrap();
        demo
    }

    fn wasm_opt(&self, script: &str) {
        executable(&self.0.join("bin/wasm-opt"), script);
    }

    fn run(&self, args: &[&str]) -> (bool, String) {
        let out = self
            .command()
            .env("PATH", self.0.join("bin"))
            .args(args)
            .output()
            .unwrap();
        (
            out.status.success(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    }

    fn build(&self, args: &[&str]) -> String {
        let (ok, error) = self.run(&[&["build", "--release"], args].concat());
        assert!(ok, "{error}");
        error
    }

    fn pkg(&self) -> PathBuf {
        self.0.join("target/weave/demo-page/pkg")
    }

    fn manifest(&self) -> serde_json::Value {
        let text = fs::read(self.pkg().join("weave-manifest.json")).unwrap();
        serde_json::from_slice(&text).unwrap()
    }

    fn hash(&self) -> String {
        self.manifest()["hash"].as_str().unwrap().to_owned()
    }

    fn wasm(&self) -> Vec<u8> {
        fs::read(self.pkg().join(self.hash()).join("demo_page_bg.wasm")).unwrap()
    }

    /// The names in the package folder, sorted.
    fn entries(&self) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(self.pkg())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .filter(|name| name != ".weave-lock")
            .collect();
        names.sort();
        names
    }
}

fn sorted<const N: usize>(names: [&str; N]) -> Vec<String> {
    let mut names = names.map(str::to_owned).to_vec();
    names.sort();
    names
}

#[test]
fn build_puts_the_package_into_a_folder_with_the_hash_of_its_content() {
    let demo = Demo::release("hash");
    demo.wasm_opt(WASM_OPT);
    demo.build(&[]);
    let first = demo.hash();
    assert!(
        first.len() == 16
            && first
                .bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')),
        "{first}"
    );
    assert_eq!(
        demo.manifest(),
        serde_json::json!({"version": 1, "package": "demo_page", "hash": first})
    );
    assert_eq!(demo.entries(), sorted([&first, "weave-manifest.json"]));
    assert!(demo.pkg().join(&first).join("demo_page.js").is_file());

    // The same content: the same hash, and no `previous`.
    demo.build(&[]);
    assert_eq!(demo.hash(), first);
    assert!(demo.manifest().get("previous").is_none());

    // Another content: the folder before it stays, also after the same build.
    fs::write(demo.0.join("marker"), "two").unwrap();
    demo.build(&[]);
    let second = demo.hash();
    assert_ne!(second, first);
    demo.build(&[]);
    assert_eq!(demo.manifest()["previous"], first.as_str());
    assert_eq!(
        demo.entries(),
        sorted([&first, &second, "weave-manifest.json"])
    );

    // Older folders go. Files of others stay. A broken folder is written again.
    fs::create_dir(demo.pkg().join("mine")).unwrap();
    fs::write(demo.pkg().join("notes.txt"), "n").unwrap();
    fs::create_dir(demo.pkg().join(".staging-1")).unwrap();
    fs::write(demo.pkg().join(&second).join("demo_page_bg.wasm"), "broken").unwrap();
    fs::write(demo.0.join("marker"), "three").unwrap();
    demo.build(&[]);
    let third = demo.hash();
    assert_eq!(
        demo.entries(),
        sorted([&second, &third, "mine", "notes.txt", "weave-manifest.json"])
    );
    fs::write(demo.pkg().join(&third).join("demo_page_bg.wasm"), "broken").unwrap();
    demo.build(&[]);
    assert_eq!(demo.hash(), third);
    assert!(demo.wasm().ends_with(b"three"));
}

#[test]
fn a_failed_build_leaves_the_package_in_use() {
    let demo = Demo::release("keep");
    demo.wasm_opt(WASM_OPT);
    demo.build(&[]);
    let (manifest, entries) = (demo.manifest(), demo.entries());
    fs::write(demo.0.join("marker"), "two").unwrap();

    fs::write(demo.0.join("fail-server"), "").unwrap();
    assert!(!demo.run(&["build", "--release"]).0);
    assert_eq!(demo.manifest(), manifest);
    fs::remove_file(demo.0.join("fail-server")).unwrap();

    let wasm = demo
        .0
        .join("target/wasm32-unknown-unknown/release/demo_page.wasm");
    fs::write(&wasm, "broken").unwrap();
    assert!(!demo.run(&["build", "--release"]).0);
    assert_eq!(demo.manifest(), manifest);
    fs::write(&wasm, b"\0asm\x01\0\0\0").unwrap();

    demo.build(&[]);
    assert_eq!(
        demo.entries().len(),
        entries.len() + 1,
        "no staging folder stays"
    );
}

#[test]
fn dev_uses_plain_names_and_build_removes_them() {
    let demo = Demo::release("switch");
    demo.wasm_opt(WASM_OPT);
    // What an older Weave left.
    fs::create_dir_all(demo.pkg().join("snippets")).unwrap();
    for file in ["demo_page.js", "demo_page_bg.wasm", "snippets/old.js"] {
        fs::write(demo.pkg().join(file), "old").unwrap();
    }
    demo.build(&[]);
    let hash = demo.hash();
    assert_eq!(demo.entries(), sorted([&hash, "weave-manifest.json"]));

    executable(
        &demo.server(),
        "#!/bin/sh\ntest -f \"$WEAVE_PKG_DIR/demo_page.js\" || exit 11\n\
         test ! -e \"$WEAVE_PKG_DIR/weave-manifest.json\" || exit 12\n",
    );
    fs::remove_file(demo.0.join("wasm-opt-args")).unwrap();
    for release in [&[][..], &["--release"]] {
        if !release.is_empty() {
            fs::create_dir_all(demo.0.join("target/release")).unwrap();
            fs::copy(demo.server(), demo.0.join("target/release/demo-page")).unwrap();
        }
        let (ok, error) = demo.run(&[&["dev", "--no-watch"], release].concat());
        assert!(ok, "{error}");
    }
    assert!(!demo.0.join("wasm-opt-args").exists(), "dev is fast");

    demo.build(&[]);
    assert_eq!(
        demo.entries(),
        sorted([&demo.hash(), "weave-manifest.json"])
    );
}

#[test]
fn wasm_opt_makes_the_release_file_with_the_named_features() {
    let demo = Demo::release("opt");
    demo.wasm_opt(WASM_OPT);
    demo.build(&[]);
    assert!(demo.wasm().ends_with(b"one"));
    let args = fs::read_to_string(demo.0.join("wasm-opt-args")).unwrap();
    for flag in [
        "-Oz",
        "--mvp-features",
        "--enable-bulk-memory",
        "--enable-multivalue",
        "--enable-mutable-globals",
        "--enable-nontrapping-float-to-int",
        "--enable-reference-types",
        "--enable-sign-ext",
    ] {
        assert!(
            args.split_whitespace().any(|arg| arg == flag),
            "{flag}: {args}"
        );
    }

    fs::remove_file(demo.0.join("wasm-opt-args")).unwrap();
    demo.build(&["--wasm-opt", "off"]);
    let (ok, error) = demo.run(&["build"]);
    assert!(ok, "{error}");
    assert!(
        !demo.0.join("wasm-opt-args").exists(),
        "off and a debug build"
    );
    assert!(!demo.wasm().ends_with(b"one"));
}

#[test]
fn a_missing_or_failing_wasm_opt_is_an_error_only_when_it_is_required() {
    // Not there, fails after it wrote a part, or succeeds without a file or
    // with a file that is not WebAssembly.
    let cases = [
        ("none", None),
        (
            "fails",
            Some("#!/bin/sh\nfor out; do :; done\necho part > \"$out\"\nexit 1\n"),
        ),
        ("silent", Some("#!/bin/sh\nexit 0\n")),
        (
            "garbage",
            Some("#!/bin/sh\nfor out; do :; done\necho nonsense > \"$out\"\n"),
        ),
    ];
    for (case, script) in cases {
        let demo = Demo::release(case);
        if let Some(script) = script {
            demo.wasm_opt(script);
        }
        let (ok, error) = demo.run(&["build", "--release", "--wasm-opt", "require"]);
        assert!(!ok && error.contains("wasm-opt"), "{case}: {error}");
        assert!(!demo.pkg().join("weave-manifest.json").exists(), "{case}");

        let error = demo.build(&["--wasm-opt", "auto"]);
        assert!(
            error.contains("wasm-opt") && error.contains("not optimized"),
            "{case}: {error}"
        );
        assert!(demo.wasm().starts_with(b"\0asm"), "{case}");
        assert_eq!(demo.entries().len(), 2, "{case}");
    }
}

#[test]
fn require_needs_a_release_build_and_dev_has_no_wasm_opt_flag() {
    let demo = Demo::release("flags");
    let (ok, error) = demo.run(&["build", "--wasm-opt", "require"]);
    assert!(!ok && error.contains("--release"), "{error}");
    let (ok, error) = demo.run(&["dev", "--no-watch", "--wasm-opt", "off"]);
    assert!(!ok && error.contains("--wasm-opt"), "{error}");
}

/// Every file and folder below `dir` with its content, sorted.
fn snapshot(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut found = Vec::new();
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.file_name().is_some_and(|name| name == ".weave-lock") {
            continue;
        }
        if path.is_dir() {
            found.extend(snapshot(&path));
            found.push((path, Vec::new()));
        } else {
            let content = fs::read(&path).unwrap();
            found.push((path, content));
        }
    }
    found.sort();
    found
}

#[test]
fn a_build_waits_while_another_one_holds_the_package_folder() {
    for (case, args) in [
        ("lock-build", &["build", "--release"][..]),
        ("lock-dev", &["dev", "--no-watch"][..]),
    ] {
        let demo = Demo::release(case);
        demo.wasm_opt(WASM_OPT);
        executable(&demo.server(), "#!/bin/sh\nexit 0\n");
        demo.build(&[]);
        // What another build has at this time.
        fs::create_dir(demo.pkg().join(".staging-1")).unwrap();
        fs::write(demo.pkg().join(".staging-1/demo_page.js"), "half").unwrap();
        fs::write(demo.pkg().join("demo_page.js"), "plain").unwrap();
        let other = fs::File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .open(demo.pkg().join(".weave-lock"))
            .unwrap();
        other.lock().unwrap();
        let before = snapshot(&demo.pkg());
        fs::write(demo.0.join("marker"), "two").unwrap();

        let mut child = demo
            .command()
            .env("PATH", demo.0.join("bin"))
            .args(args)
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut lines = BufReader::new(child.stderr.take().unwrap()).lines();
        let waits = lines
            .by_ref()
            .map(Result::unwrap)
            .any(|line| line.contains("waiting for another build"));
        assert!(waits, "{case}: it ended without waiting");
        assert!(child.try_wait().unwrap().is_none(), "{case}");
        assert_eq!(snapshot(&demo.pkg()), before, "{case}");

        other.unlock().unwrap();
        let rest: Vec<_> = lines.map(Result::unwrap).collect();
        assert!(child.wait().unwrap().success(), "{case}: {rest:?}");
        assert!(!demo.pkg().join(".staging-1").exists() || case == "lock-dev");
    }
}

#[test]
fn a_lock_file_that_a_stopped_build_left_blocks_nothing() {
    let demo = Demo::release("stale-lock");
    fs::create_dir_all(demo.pkg()).unwrap();
    fs::write(demo.pkg().join(".weave-lock"), "1234").unwrap();
    let error = demo.build(&[]);
    assert!(!error.contains("waiting"), "{error}");
    assert!(demo.pkg().join("weave-manifest.json").is_file());
}
