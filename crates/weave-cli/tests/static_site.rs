//! `weave build --static`: the output folder (ADR 0021). Cargo and the server
//! binary are stubs.
#![cfg(unix)]

use std::fs;
use std::os::unix::fs::{PermissionsExt as _, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{Duration, Instant};

const MARK: &str = ".weave-static";

/// The mark of an output with these files.
fn mark(files: &[&str]) -> String {
    serde_json::json!({ "version": 1, "files": files }).to_string()
}

struct Demo(PathBuf);

impl Demo {
    fn new(case: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("weave-static-{case}-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let dir = dir.canonicalize().unwrap();
        let demo = Self(dir);
        let app = demo.app();
        fs::create_dir_all(app.join("public")).unwrap();
        fs::create_dir_all(app.join("src")).unwrap();
        demo.write("app/public/keep.css", "css");
        demo.write("app/Cargo.toml", "[package]");
        let metadata = serde_json::json!({
            "target_directory": demo.0.join("target"),
            "packages": [{"name": "demo-page", "manifest_path": app.join("Cargo.toml")}]
        });
        demo.write("app/metadata.json", &metadata.to_string());
        executable(
            &demo.0.join("cargo"),
            &format!(
                "#!/bin/sh\ncase \"$1\" in\n    metadata) cat '{}' ;;\n    build|rustc) ;;\n    *) exit 64 ;;\nesac\n",
                app.join("metadata.json").display()
            ),
        );
        demo.write(
            "target/wasm32-unknown-unknown/debug/demo_page.wasm",
            "\0asm\u{1}\0\0\0",
        );
        fs::create_dir_all(demo.0.join("target/debug")).unwrap();
        demo.server(EXPORTS);
        demo
    }

    fn app(&self) -> PathBuf {
        self.0.join("app")
    }

    fn write(&self, path: &str, content: &str) {
        let path = self.0.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    fn read(&self, path: &str) -> String {
        fs::read_to_string(self.0.join(path)).unwrap_or_else(|error| panic!("{path}: {error}"))
    }

    fn server(&self, script: &str) {
        executable(&self.0.join("target/debug/demo-page"), script);
    }

    /// `weave build --static` with more arguments, in the folder of the app.
    fn build(&self, arguments: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_weave"))
            .current_dir(self.app())
            .env("CARGO", self.0.join("cargo"))
            .env("SEEN", self.0.join("seen"))
            .env_remove("WEAVE_PUBLIC_DIR")
            .env_remove("WEAVE_PKG_DIR")
            .env_remove("WEAVE_DEV_BUILD")
            .env_remove("WEAVE_STATIC_DIR")
            .env_remove("WEAVE_STATIC_START_SECS")
            .env_remove("WEAVE_STATIC_END_SECS")
            .args(["build", "--static"])
            .args(arguments)
            .output()
            .unwrap()
    }

    /// The names in a folder, sorted.
    fn list(&self, path: &str) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(self.0.join(path))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }
}

impl Drop for Demo {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const EXPORTS: &str = r#"#!/bin/sh
printf '%s\n%s\n%s\n%s\n' "$WEAVE_STATIC_DIR" "$WEAVE_PKG_DIR" "$WEAVE_PUBLIC_DIR" "${WEAVE_DEV_BUILD-none}" > "$SEEN"
mkdir "$WEAVE_STATIC_DIR" || exit 9
printf new > "$WEAVE_STATIC_DIR/index.html"
: > "$WEAVE_STATIC_DIR/.nojekyll"
"#;

fn executable(path: &Path, script: &str) {
    fs::write(path, script).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

#[track_caller]
fn succeeds(out: &Output) {
    assert!(out.status.success(), "{}", stderr(out));
}

#[track_caller]
fn fails_with(out: &Output, part: &str) {
    assert!(!out.status.success(), "{out:?}");
    assert!(stderr(out).contains(part), "{part:?}: {}", stderr(out));
}

#[test]
fn the_default_output_is_in_the_target_folder_and_has_the_mark() {
    let demo = Demo::new("default");
    let out = demo.build(&[]);
    succeeds(&out);
    let site = "target/weave/demo-page/site";
    assert_eq!(demo.list(site), [".nojekyll", MARK, "index.html"]);
    assert!(
        String::from_utf8_lossy(&out.stdout).contains(&demo.0.join(site).display().to_string())
    );
    let seen = demo.read("seen");
    let seen: Vec<&str> = seen.lines().collect();
    assert_ne!(Path::new(seen[0]), demo.0.join(site), "a staging folder");
    assert!(Path::new(seen[0]).is_absolute());
    assert_eq!(
        Path::new(seen[1]),
        demo.0.join("target/weave/demo-page/pkg")
    );
    assert_eq!(Path::new(seen[2]), demo.app().join("public"));
    assert_eq!(seen[3], "none");
    // The staging folder is gone.
    assert_eq!(demo.list("target/weave/demo-page"), ["pkg", "site"]);
}

#[test]
fn an_empty_or_marked_folder_is_replaced() {
    let demo = Demo::new("replace");
    fs::create_dir(demo.0.join("empty")).unwrap();
    demo.write("old/.weave-static", &mark(&["gone.html"]));
    demo.write("old/gone.html", "old");
    // `--out` is relative to the current folder.
    for (argument, folder) in [
        ("../empty", "empty"),
        ("../old", "old"),
        ("../new/a", "new/a"),
    ] {
        succeeds(&demo.build(&["--out", argument]));
        assert_eq!(
            demo.list(folder),
            [".nojekyll", MARK, "index.html"],
            "{folder}"
        );
    }
    assert_eq!(
        demo.list("."),
        ["app", "cargo", "empty", "new", "old", "seen", "target"]
    );
}

#[test]
fn another_folder_a_file_and_a_link_are_refused() {
    let demo = Demo::new("refused");
    demo.write("mine/keep.txt", "mine");
    demo.write("file", "mine");
    demo.write("marked/.weave-static", "");
    demo.write("marked/keep.txt", "mine");
    symlink(demo.0.join("marked"), demo.0.join("link")).unwrap();
    // A mark that is a folder or a link is not the mark of the CLI.
    fs::create_dir_all(demo.0.join("fake/.weave-static")).unwrap();
    fails_with(&demo.build(&["--out", "../mine"]), "not empty");
    fails_with(&demo.build(&["--out", "../fake"]), "not empty");
    fails_with(&demo.build(&["--out", "../file"]), "not a folder");
    fails_with(&demo.build(&["--out", "../link"]), "symbolic link");
    assert_eq!(demo.read("mine/keep.txt"), "mine");
    assert_eq!(demo.read("file"), "mine");
    assert_eq!(demo.read("marked/keep.txt"), "mine");
    assert!(!demo.0.join("seen").exists(), "the app does not run");
}

#[test]
fn the_project_and_public_are_refused() {
    let demo = Demo::new("project");
    // Also with a mark.
    demo.write("app/.weave-static", "");
    demo.write("app/public/.weave-static", "");
    demo.write(".weave-static", "");
    for argument in [".", "..", "public", "public/site", "src/../public", "/"] {
        let out = demo.build(&["--out", argument]);
        assert!(!out.status.success(), "{argument}: {out:?}");
        assert!(
            stderr(&out).contains("--out"),
            "{argument}: {}",
            stderr(&out)
        );
    }
    assert_eq!(demo.read("app/public/keep.css"), "css");
    assert_eq!(demo.read("app/Cargo.toml"), "[package]");
    assert!(!demo.app().join("public/site").exists());
    assert!(!demo.0.join("seen").exists(), "the app does not run");
}

// Without a `public` folder, only the rule for the project stops these.
#[test]
fn the_project_is_refused_without_a_public_folder() {
    let demo = Demo::new("no-public");
    fs::remove_dir_all(demo.app().join("public")).unwrap();
    demo.write("app/.weave-static", "");
    demo.write(".weave-static", "");
    for argument in [".", ".."] {
        fails_with(&demo.build(&["--out", argument]), "is the project");
    }
    assert_eq!(demo.read("app/Cargo.toml"), "[package]");
}

#[test]
fn a_failed_export_leaves_the_old_output() {
    let demo = Demo::new("failed");
    demo.write("out/.weave-static", &mark(&["index.html"]));
    demo.write("out/index.html", "old");
    demo.server("#!/bin/sh\nmkdir \"$WEAVE_STATIC_DIR\"\nprintf half > \"$WEAVE_STATIC_DIR/index.html\"\nexit 3\n");
    fails_with(&demo.build(&["--out", "../out"]), "the export failed");
    assert_eq!(demo.read("out/index.html"), "old");
    // A server that fails after it wrote all files.
    demo.server(
        "#!/bin/sh\nmkdir \"$WEAVE_STATIC_DIR\"\n: > \"$WEAVE_STATIC_DIR/.nojekyll\"\nexit 3\n",
    );
    fails_with(&demo.build(&["--out", "../out"]), "the export failed");
    assert_eq!(demo.read("out/index.html"), "old");
    // A server that stops with success without all files.
    demo.server("#!/bin/sh\nmkdir \"$WEAVE_STATIC_DIR\"\nexit 0\n");
    fails_with(&demo.build(&["--out", "../out"]), "the export failed");
    assert_eq!(demo.read("out/index.html"), "old");
    // A server that stops with success without an export.
    demo.server("#!/bin/sh\nexit 0\n");
    fails_with(&demo.build(&["--out", "../out"]), "weave::serve");
    assert_eq!(demo.read("out/index.html"), "old");
    assert_eq!(demo.list("."), ["app", "cargo", "out", "target"]);
}

#[test]
fn a_server_that_does_not_export_is_stopped() {
    let demo = Demo::new("stuck");
    demo.server("#!/bin/sh\necho $$ > \"$SEEN\"\nexec sleep 60\n");
    let start = Instant::now();
    let out = Command::new(env!("CARGO_BIN_EXE_weave"))
        .current_dir(demo.app())
        .env("CARGO", demo.0.join("cargo"))
        .env("SEEN", demo.0.join("seen"))
        .env("WEAVE_STATIC_START_SECS", "1")
        .args(["build", "--static", "--out", "../out"])
        .output()
        .unwrap();
    fails_with(&out, "weave::serve");
    assert!(start.elapsed() < Duration::from_secs(30));
    assert!(!demo.0.join("out").exists());
    let id = demo.read("seen");
    let alive = Command::new("kill")
        .args(["-0", id.trim()])
        .output()
        .unwrap();
    assert!(!alive.status.success(), "the server still runs");
}

#[test]
fn a_slow_export_that_started_is_not_stopped() {
    let demo = Demo::new("slow");
    demo.server(
        "#!/bin/sh\nmkdir \"$WEAVE_STATIC_DIR\"\nsleep 2\n: > \"$WEAVE_STATIC_DIR/.nojekyll\"\n",
    );
    let out = Command::new(env!("CARGO_BIN_EXE_weave"))
        .current_dir(demo.app())
        .env("CARGO", demo.0.join("cargo"))
        .env("WEAVE_STATIC_START_SECS", "1")
        .args(["build", "--static", "--out", "../out"])
        .output()
        .unwrap();
    succeeds(&out);
    assert_eq!(demo.list("out"), [".nojekyll", MARK]);
}

#[test]
fn out_needs_static() {
    let out = Command::new(env!("CARGO_BIN_EXE_weave"))
        .args(["build", "--out", "dist"])
        .output()
        .unwrap();
    fails_with(&out, "--static");
}

#[test]
fn a_folder_that_a_stopped_build_left_is_removed() {
    let demo = Demo::new("stale");
    // What a stopped build leaves: its own folder, with its lock file.
    demo.write(".out.weave-staging-1/.weave-staging", "");
    demo.write(".out.weave-staging-1/site/index.html", "half");
    // A folder with the same kind of name that is not from weave.
    demo.write(".out.weave-staging-2/keep.txt", "mine");
    succeeds(&demo.build(&["--out", "../out"]));
    assert!(!demo.0.join(".out.weave-staging-1").exists());
    assert_eq!(demo.read(".out.weave-staging-2/keep.txt"), "mine");
}

/// Writes each file, then the mark of an output with these files.
fn old_output(demo: &Demo, folder: &str, files: &[&str]) {
    for file in files {
        demo.write(&format!("{folder}/{file}"), "old");
    }
    demo.write(&format!("{folder}/{MARK}"), &mark(files));
}

#[test]
fn the_mark_lists_the_files_that_weave_wrote() {
    let demo = Demo::new("list");
    demo.server(
        "#!/bin/sh\nd=\"$WEAVE_STATIC_DIR\"\nmkdir -p \"$d/b/c\"\nprintf 1 > \"$d/z.html\"\n\
         printf 2 > \"$d/b/c/a.html\"\n: > \"$d/.nojekyll\"\n",
    );
    succeeds(&demo.build(&["--out", "../out"]));
    let first = demo.read("out/.weave-static");
    let found: serde_json::Value = serde_json::from_str(&first).expect("JSON");
    assert_eq!(
        found,
        serde_json::json!({"version": 1, "files": [".nojekyll", "b/c/a.html", "z.html"]})
    );
    succeeds(&demo.build(&["--out", "../out"]));
    assert_eq!(demo.read("out/.weave-static"), first);
}

#[test]
fn an_output_with_a_file_of_the_user_is_refused() {
    let demo = Demo::new("own-files");
    for (case, own, named) in [
        ("cname", "CNAME", "CNAME"),
        ("git", ".git/config", ".git"),
        ("nested", "docs/mine.txt", "docs/mine.txt"),
    ] {
        old_output(&demo, case, &["index.html", "docs/index.html"]);
        demo.write(&format!("{case}/{own}"), "mine");
        let out = demo.build(&["--out", &format!("../{case}")]);
        fails_with(&out, named);
        fails_with(&out, "did not write");
        assert_eq!(demo.read(&format!("{case}/{own}")), "mine");
        assert_eq!(demo.read(&format!("{case}/index.html")), "old");
    }
    // An empty folder that weave did not make.
    old_output(&demo, "folder", &["index.html"]);
    fs::create_dir(demo.0.join("folder/uploads")).unwrap();
    fails_with(&demo.build(&["--out", "../folder"]), "uploads");
    assert!(demo.0.join("folder/uploads").is_dir());
    // A link, also at the place of a file of weave.
    old_output(&demo, "link", &["index.html"]);
    demo.write("target-of-link", "mine");
    fs::remove_file(demo.0.join("link/index.html")).unwrap();
    symlink(
        demo.0.join("target-of-link"),
        demo.0.join("link/index.html"),
    )
    .unwrap();
    fails_with(&demo.build(&["--out", "../link"]), "symbolic link");
    assert_eq!(demo.read("target-of-link"), "mine");
    assert!(!demo.0.join("seen").exists(), "the app does not run");
}

#[test]
fn a_changed_or_missing_file_and_ds_store_are_no_reason_to_refuse() {
    let demo = Demo::new("changed");
    old_output(&demo, "out", &["index.html", "docs/index.html"]);
    demo.write("out/index.html", "changed by the user");
    fs::remove_file(demo.0.join("out/docs/index.html")).unwrap();
    demo.write("out/.DS_Store", "finder");
    demo.write("out/docs/.DS_Store", "finder");
    succeeds(&demo.build(&["--out", "../out"]));
    assert_eq!(demo.list("out"), [".nojekyll", MARK, "index.html"]);
    // A folder that only the Finder touched is empty.
    demo.write("new/.DS_Store", "finder");
    succeeds(&demo.build(&["--out", "../new"]));
}

#[test]
fn an_output_with_a_broken_mark_is_refused() {
    let demo = Demo::new("broken-mark");
    let large = format!("{}{}", mark(&["index.html"]), " ".repeat(16 * 1024 * 1024));
    for (case, text) in [
        ("empty", ""),
        ("text", "not JSON"),
        ("version", r#"{"version":2,"files":["index.html"]}"#),
        ("shape", r#"{"version":1,"files":[7]}"#),
        ("large", large.as_str()),
    ] {
        demo.write(&format!("{case}/index.html"), "old");
        demo.write(&format!("{case}/{MARK}"), text);
        fails_with(&demo.build(&["--out", &format!("../{case}")]), MARK);
        assert_eq!(demo.read(&format!("{case}/index.html")), "old", "{case}");
    }
    // A path in the mark never removes a file.
    demo.write("outside.txt", "mine");
    old_output(&demo, "out", &["index.html"]);
    demo.write(
        "out/.weave-static",
        &mark(&["index.html", "../outside.txt"]),
    );
    succeeds(&demo.build(&["--out", "../out"]));
    assert_eq!(demo.read("outside.txt"), "mine");
}

#[test]
fn a_file_that_appears_during_the_build_is_kept() {
    let demo = Demo::new("during");
    old_output(&demo, "out", &["index.html"]);
    demo.server(&format!(
        "{EXPORTS}printf mine > '{}'\n",
        demo.0.join("out/CNAME").display()
    ));
    fails_with(&demo.build(&["--out", "../out"]), "CNAME");
    assert_eq!(demo.read("out/CNAME"), "mine");
    assert_eq!(demo.read("out/index.html"), "old");
}

/// What a build leaves when it is stopped between the two renames.
fn stopped_between_the_renames(demo: &Demo) {
    demo.write(".out.weave-staging-1/.weave-staging", "");
    old_output(demo, ".out.weave-staging-1/old", &["index.html"]);
    demo.write(
        ".out.weave-staging-1/site/index.html",
        "new and not published",
    );
}

#[test]
fn the_old_output_of_a_stopped_build_is_put_back() {
    let demo = Demo::new("recover");
    stopped_between_the_renames(&demo);
    demo.server("#!/bin/sh\nexit 3\n");
    fails_with(&demo.build(&["--out", "../out"]), "the export failed");
    assert_eq!(demo.read("out/index.html"), "old");
    assert_eq!(demo.list("."), ["app", "cargo", "out", "target"]);
}

#[test]
fn a_build_after_a_stopped_build_replaces_the_old_output() {
    let demo = Demo::new("recover-ok");
    stopped_between_the_renames(&demo);
    succeeds(&demo.build(&["--out", "../out"]));
    assert_eq!(demo.read("out/index.html"), "new");
    assert_eq!(demo.list("."), ["app", "cargo", "out", "seen", "target"]);
}

#[test]
fn the_old_output_of_a_stopped_build_stays_beside_an_unmarked_folder() {
    let demo = Demo::new("recover-unmarked");
    stopped_between_the_renames(&demo);
    demo.write("out/keep.txt", "mine");
    fails_with(&demo.build(&["--out", "../out"]), "not empty");
    // Also when the folder can be replaced, but has no mark.
    fs::remove_file(demo.0.join("out/keep.txt")).unwrap();
    demo.server("#!/bin/sh\nexit 3\n");
    fails_with(&demo.build(&["--out", "../out"]), "the export failed");
    assert_eq!(demo.read(".out.weave-staging-1/old/index.html"), "old");
}

#[test]
fn a_server_that_does_not_end_after_the_export_is_stopped() {
    let demo = Demo::new("no-end");
    old_output(&demo, "out", &["index.html"]);
    demo.server(&format!("{EXPORTS}echo $$ > \"$SEEN\"\nexec sleep 60\n"));
    let start = Instant::now();
    let out = Command::new(env!("CARGO_BIN_EXE_weave"))
        .current_dir(demo.app())
        .env("CARGO", demo.0.join("cargo"))
        .env("SEEN", demo.0.join("seen"))
        .env("WEAVE_STATIC_END_SECS", "1")
        .args(["build", "--static", "--out", "../out"])
        .output()
        .unwrap();
    fails_with(&out, "did not end");
    assert!(start.elapsed() < Duration::from_secs(30));
    assert_eq!(demo.read("out/index.html"), "old");
    let id = demo.read("seen");
    let alive = Command::new("kill")
        .args(["-0", id.trim()])
        .output()
        .unwrap();
    assert!(!alive.status.success(), "the server still runs");
}

#[test]
fn the_old_output_is_back_also_when_cargo_fails() {
    let demo = Demo::new("recover-cargo");
    stopped_between_the_renames(&demo);
    executable(
        &demo.0.join("cargo"),
        &format!(
            "#!/bin/sh\ncase \"$1\" in\n    metadata) cat '{}' ;;\n    *) exit 1 ;;\nesac\n",
            demo.app().join("metadata.json").display()
        ),
    );
    let out = demo.build(&["--out", "../out"]);
    assert!(!out.status.success(), "{out:?}");
    assert_eq!(demo.read("out/index.html"), "old");
}

#[test]
fn a_release_static_build_prints_the_browser_file_after_the_static_site() {
    let demo = Demo::new("release-size");
    let release = demo.0.join("target/wasm32-unknown-unknown/release");
    fs::create_dir_all(&release).unwrap();
    fs::write(release.join("demo_page.wasm"), b"\0asm\x01\0\0\0").unwrap();
    fs::create_dir_all(demo.0.join("target/release")).unwrap();
    executable(&demo.0.join("target/release/demo-page"), EXPORTS);
    let out = demo.build(&["--release", "--wasm-opt", "off"]);
    succeeds(&out);
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    let lines: Vec<&str> = text.lines().collect();
    let site = lines
        .iter()
        .position(|line| line.starts_with("static site:"))
        .unwrap_or_else(|| panic!("no static site line in {text}"));
    assert!(
        lines[site + 1].starts_with("browser file: raw "),
        "the size follows the static site line: {text}"
    );
}
