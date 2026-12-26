//! `weave build` for an app whose library has a name of its own (issue 243):
//! which file it reads, which names the browser package and the server get,
//! and when it stops before Cargo runs.
#![cfg(unix)]

use std::fs;
use std::net::{TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use weave_browser_test::Page;

/// A folder with a stub of Cargo. The app is `demo-page`, and a second package of
/// the workspace (`other`, with its own library) is in the metadata too.
struct Stub {
    dir: PathBuf,
}

fn lib(name: &str, kind: &[&str]) -> Value {
    json!({ "name": name, "kind": kind, "crate_types": kind })
}

fn bin(name: &str) -> Value {
    json!({ "name": name, "kind": ["bin"], "crate_types": ["bin"] })
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

impl Stub {
    fn new(case: &str, targets: Vec<Value>) -> Self {
        let dir =
            std::env::temp_dir().join(format!("weave-lib-name-{case}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("other")).unwrap();
        let dir = dir.canonicalize().unwrap();
        fs::write(dir.join("Cargo.toml"), "[package]").unwrap();
        fs::write(dir.join("other/Cargo.toml"), "[package]").unwrap();
        fs::create_dir_all(dir.join("target")).unwrap();
        let metadata = json!({
            "target_directory": dir.join("target"),
            "workspace_root": dir,
            "packages": [
                {
                    "name": "other",
                    "manifest_path": dir.join("other/Cargo.toml"),
                    "targets": [lib("other_lib", &["cdylib", "rlib"])],
                },
                {
                    "name": "demo-page",
                    "manifest_path": dir.join("Cargo.toml"),
                    "targets": targets,
                },
            ],
        });
        fs::write(dir.join("metadata.json"), metadata.to_string()).unwrap();
        let cargo = dir.join("cargo");
        fs::write(
            &cargo,
            r#"#!/bin/sh
echo "$@" >> calls
case "$1" in
    metadata) cat metadata.json ;;
    build|rustc) ;;
    *) exit 64 ;;
esac
"#,
        )
        .unwrap();
        fs::set_permissions(&cargo, fs::Permissions::from_mode(0o755)).unwrap();
        Self { dir }
    }

    /// Writes the WebAssembly file that Cargo would write for `name`.
    fn wasm(&self, profile: &str, name: &str) {
        let folder = self.dir.join("target/wasm32-unknown-unknown").join(profile);
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join(format!("{name}.wasm")), b"\0asm\x01\0\0\0").unwrap();
    }

    fn weave_build(&self, extra: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_weave"))
            .current_dir(&self.dir)
            .env("CARGO", self.dir.join("cargo"))
            .env_remove("WEAVE_PUBLIC_DIR")
            .env_remove("WEAVE_PKG_DIR")
            .env_remove("WEAVE_DEV_BUILD")
            .arg("build")
            .args(extra)
            .arg("--manifest-path")
            .arg(self.dir.join("Cargo.toml"))
            .output()
            .unwrap()
    }

    /// The lines of the stub: each Cargo command that ran, without `metadata`.
    fn builds(&self) -> Vec<String> {
        let calls = fs::read_to_string(self.dir.join("calls")).unwrap_or_default();
        calls
            .lines()
            .filter(|line| !line.starts_with("metadata "))
            .map(str::to_owned)
            .collect()
    }

    /// Whether a folder of the package has `file`: the package folder is `<hash>/`.
    fn package_has(&self, file: &str) -> bool {
        let pkg = self.dir.join("target/weave/demo-page/pkg");
        fs::read_dir(pkg)
            .into_iter()
            .flatten()
            .flatten()
            .any(|entry| entry.path().join(file).is_file())
    }
}

impl Drop for Stub {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn a_library_named_shop_is_built_from_shop_wasm() {
    let stub = Stub::new(
        "shop",
        vec![lib("shop", &["cdylib", "rlib"]), bin("demo-page")],
    );
    // Only the file of the library name exists: the package name must not be used.
    stub.wasm("debug", "shop");
    let out = stub.weave_build(&[]);
    assert!(out.status.success(), "{}", stderr(&out));
    // The browser names stay those of the package: `demo_page.js` and `demo_page_bg.wasm`.
    assert!(stub.package_has("demo_page_bg.wasm"));
    assert!(stub.package_has("demo_page.js"));
    assert!(!stub.package_has("shop_bg.wasm"));
}

#[test]
fn a_debug_build_of_a_library_that_is_not_a_cdylib_stops_before_cargo() {
    let stub = Stub::new(
        "rlib-debug",
        vec![lib("demo_page", &["rlib"]), bin("demo-page")],
    );
    let out = stub.weave_build(&[]);
    assert!(!out.status.success());
    let message = stderr(&out);
    assert!(message.contains("cdylib"), "{message}");
    assert!(message.contains("crate-type"), "{message}");
    assert!(message.contains("[lib]"), "{message}");
    assert!(stub.builds().is_empty(), "Cargo ran: {:?}", stub.builds());
}

#[test]
fn a_release_build_of_a_library_that_is_only_an_rlib_still_builds() {
    // `weave build --release` makes the browser library a cdylib itself (ADR 0035).
    let stub = Stub::new(
        "rlib-release",
        vec![lib("demo_page", &["rlib"]), bin("demo-page")],
    );
    stub.wasm("release", "demo_page");
    let out = stub.weave_build(&["--release", "--wasm-opt", "off"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(
        stub.builds().iter().any(|line| line.starts_with("rustc ")),
        "{:?}",
        stub.builds()
    );
}

#[test]
fn the_server_is_the_only_binary_of_the_package() {
    let stub = Stub::new(
        "one-bin",
        vec![lib("demo_page", &["cdylib", "rlib"]), bin("server-x")],
    );
    stub.wasm("debug", "demo_page");
    let out = stub.weave_build(&[]);
    assert!(out.status.success(), "{}", stderr(&out));
    let server = stub.dir.join("target/debug/server-x");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains(&format!("server: {}", server.display())),
        "{stdout}"
    );
}

#[test]
fn the_server_is_the_binary_named_like_the_package_when_there_are_more() {
    let stub = Stub::new(
        "two-bins",
        vec![
            lib("demo_page", &["cdylib", "rlib"]),
            bin("tool"),
            bin("demo-page"),
        ],
    );
    stub.wasm("debug", "demo_page");
    let out = stub.weave_build(&[]);
    assert!(out.status.success(), "{}", stderr(&out));
    let server = stub.dir.join("target/debug/demo-page");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains(&format!("server: {}", server.display())),
        "{stdout}"
    );
}

/// The example app `examples/lib-name`: its library is `shop`, its package `lib-name`.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn an_island_loads_in_an_app_whose_library_has_its_own_name() {
    let app = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/lib-name")
        .canonicalize()
        .unwrap();
    let built = Command::new(env!("CARGO_BIN_EXE_weave"))
        .arg("build")
        .arg("--manifest-path")
        .arg(app.join("Cargo.toml"))
        .output()
        .unwrap();
    assert!(
        built.status.success(),
        "weave build failed:\n{}",
        stderr(&built)
    );
    let stdout = String::from_utf8_lossy(&built.stdout).into_owned();
    let package = line_value(&stdout, "browser package: ");
    let server = line_value(&stdout, "server: ");

    let addr = free_address();
    let _server = Running::start(&server, &package, &app, &addr);
    wait_for_port(&addr);

    let page = Page::open().await;
    page.goto(&format!("http://{addr}/")).await;
    // The island is hydrated only when the browser package of the app loads.
    page.wait_for(
        "the island is hydrated",
        "document.getElementById('counter')?.dataset.hydrated === 'true'",
    )
    .await;
    page.click("#counter").await;
    page.wait_for(
        "the click reaches the island",
        "document.getElementById('counter')?.textContent === 'Count: 4'",
    )
    .await;
}

/// The value after `prefix` in the line of `text` that starts with it.
fn line_value(text: &str, prefix: &str) -> String {
    text.lines()
        .find_map(|line| line.strip_prefix(prefix))
        .unwrap_or_else(|| panic!("no line `{prefix}` in:\n{text}"))
        .trim()
        .to_owned()
}

fn free_address() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.local_addr().unwrap().to_string()
}

fn wait_for_port(addr: &str) {
    let end = Instant::now() + Duration::from_secs(30);
    while TcpStream::connect(addr).is_err() {
        assert!(Instant::now() < end, "the server did not listen on {addr}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The server of the test, stopped when the test ends.
struct Running(Child);

impl Running {
    fn start(server: &str, package: &str, app: &Path, addr: &str) -> Self {
        let child = Command::new(server)
            .env("WEAVE_PKG_DIR", package)
            .env("WEAVE_PUBLIC_DIR", app.join("public"))
            .env("WEAVE_ADDR", addr)
            .stdout(Stdio::null())
            .spawn()
            .unwrap_or_else(|error| panic!("cannot run {server}: {error}"));
        Self(child)
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
