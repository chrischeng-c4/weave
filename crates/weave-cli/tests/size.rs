//! `weave build --release` writes Brotli level 11 `.br` files beside the
//! browser package files and prints the size of the browser file (ADR 0039).
//! The server sends the exact `.br` bytes at the first request.
#![cfg(unix)]

use std::fs;
use std::io::Read as _;
use std::os::unix::fs::PermissionsExt as _;
use std::path::PathBuf;
use std::process::{Command, Output};

use axum::body::{Body, to_bytes};
use axum::http::header::{ACCEPT_ENCODING, CONTENT_ENCODING};
use axum::http::{Request, StatusCode};
use tower::ServiceExt as _;
use weave::App;

const DOCS: &str =
    "https://github.com/chrischeng-c4/weave/blob/main/docs/operations/small-browser-file.md";

/// A folder with a stub of Cargo and the app `demo-page`, whose library is `demo_page`.
struct Stub {
    dir: PathBuf,
}

impl Stub {
    fn new(case: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("weave-size-{case}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("target")).unwrap();
        let dir = dir.canonicalize().unwrap();
        fs::write(dir.join("Cargo.toml"), "[package]").unwrap();
        let metadata = serde_json::json!({
            "target_directory": dir.join("target"),
            "workspace_root": dir,
            "packages": [{
                "name": "demo-page",
                "manifest_path": dir.join("Cargo.toml"),
                "targets": [
                    {"name": "demo_page", "kind": ["cdylib", "rlib"], "crate_types": ["cdylib", "rlib"]},
                    {"name": "demo-page", "kind": ["bin"], "crate_types": ["bin"]},
                ],
            }],
        });
        fs::write(dir.join("metadata.json"), metadata.to_string()).unwrap();
        let cargo = dir.join("cargo");
        fs::write(
            &cargo,
            "#!/bin/sh\ncase \"$1\" in\n    metadata) cat metadata.json ;;\n    build|rustc) ;;\n    *) exit 64 ;;\nesac\n",
        )
        .unwrap();
        fs::set_permissions(&cargo, fs::Permissions::from_mode(0o755)).unwrap();
        Self { dir }
    }

    /// Writes the WebAssembly file that Cargo would write for `profile`.
    fn wasm(&self, profile: &str, bytes: &[u8]) {
        let folder = self.dir.join("target/wasm32-unknown-unknown").join(profile);
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("demo_page.wasm"), bytes).unwrap();
    }

    fn weave(&self, extra: &[&str]) -> Output {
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

    fn package_dir(&self) -> PathBuf {
        self.dir.join("target/weave/demo-page/pkg")
    }

    /// The hash folder that the manifest of the package names.
    fn hash(&self) -> String {
        let text = fs::read_to_string(self.package_dir().join("weave-manifest.json")).unwrap();
        let manifest: serde_json::Value = serde_json::from_str(&text).unwrap();
        manifest["hash"].as_str().unwrap().to_owned()
    }

    /// The browser file that the server serves, as the build left it.
    fn browser_file(&self) -> PathBuf {
        self.package_dir()
            .join(self.hash())
            .join("demo_page_bg.wasm")
    }
}

impl Drop for Stub {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

/// A WebAssembly module with one custom section that holds `content`.
fn module(content: &[u8]) -> Vec<u8> {
    let mut section = vec![3];
    section.extend_from_slice(b"pad");
    section.extend_from_slice(content);
    let mut out = b"\0asm\x01\0\0\0".to_vec();
    out.push(0);
    out.extend(leb128(section.len()));
    out.extend(section);
    out
}

fn leb128(mut n: usize) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        let byte = (n & 0x7f) as u8;
        n >>= 7;
        if n == 0 {
            out.push(byte);
            return out;
        }
        out.push(byte | 0x80);
    }
}

/// Content that Brotli makes small.
fn pattern(len: usize) -> Vec<u8> {
    (0..len).map(|i| (i % 97) as u8).collect()
}

/// Content that Brotli does not make smaller.
fn noise(len: usize) -> Vec<u8> {
    let mut state = 0x2545_f491_u32;
    (0..len)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state as u8
        })
        .collect()
}

/// The Brotli bytes with level 11 and window 22 (ADR 0039).
fn reference_bytes(bytes: &[u8]) -> Vec<u8> {
    let params = brotli::enc::BrotliEncoderParams {
        quality: 11,
        lgwin: 22,
        ..Default::default()
    };
    let mut out = Vec::new();
    brotli::enc::BrotliCompress(&mut &bytes[..], &mut out, &params).unwrap();
    out
}

fn decompress(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    brotli::Decompressor::new(bytes, 4096)
        .read_to_end(&mut out)
        .expect("valid brotli");
    out
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

/// The numbers of the line `browser file: raw N bytes, brotli level 11 M bytes`.
fn size_line(text: &str) -> Option<(u64, u64)> {
    let line = text
        .lines()
        .find(|line| line.starts_with("browser file:"))?;
    let rest = line.strip_prefix("browser file: raw ")?;
    let (raw, rest) = rest.split_once(" bytes, brotli level 11 ")?;
    let brotli = rest.strip_suffix(" bytes")?;
    Some((raw.parse().ok()?, brotli.parse().ok()?))
}

#[test]
fn a_release_build_prints_the_raw_and_the_brotli_size_of_the_file() {
    let stub = Stub::new("print");
    stub.wasm("release", &module(&pattern(60_000)));
    let out = stub.weave(&["--release"]);
    assert!(out.status.success(), "{}", stderr(&out));
    let text = stdout(&out);
    let lines: Vec<&str> = text.lines().collect();
    let package = lines
        .iter()
        .position(|line| line.starts_with("browser package:"))
        .unwrap_or_else(|| panic!("no browser package line in {text}"));
    assert!(
        lines[package + 1].starts_with("browser file:"),
        "the size is printed after the browser package line: {text}"
    );

    let (raw, brotli) = size_line(&text).unwrap_or_else(|| panic!("no size line in {text}"));
    let bytes = fs::read(stub.browser_file()).unwrap();
    assert_eq!(
        raw,
        bytes.len() as u64,
        "the raw size is the length of the file"
    );
    assert_eq!(
        brotli,
        reference_bytes(&bytes).len() as u64,
        "the Brotli size is the size at level 11"
    );
}

#[test]
fn a_release_build_writes_brotli_11_files_beside_each_package_file() {
    let stub = Stub::new("br-files");
    stub.wasm("release", &module(&pattern(60_000)));
    let out = stub.weave(&["--release"]);
    assert!(out.status.success(), "{}", stderr(&out));
    let folder = stub.package_dir().join(stub.hash());
    for file in ["demo_page.js", "demo_page_bg.wasm"] {
        let plain = fs::read(folder.join(file)).unwrap();
        let expected = reference_bytes(&plain);
        assert!(expected.len() < plain.len(), "{file} should shrink");
        let br_path = folder.join(format!("{file}.br"));
        let actual = fs::read(&br_path).unwrap_or_else(|e| panic!("{}: {e}", br_path.display()));
        assert_eq!(decompress(&actual), plain, "{file}");
        assert_eq!(actual.len(), expected.len(), "{file}");
    }
}

#[test]
fn a_file_that_does_not_shrink_gets_no_brotli_file() {
    let stub = Stub::new("no-shrink");
    stub.wasm("release", &module(&noise(400_000)));
    let out = stub.weave(&["--release"]);
    assert!(out.status.success(), "{}", stderr(&out));
    let folder = stub.package_dir().join(stub.hash());
    assert!(!folder.join("demo_page_bg.wasm.br").exists());
    let (_, brotli) = size_line(&stdout(&out)).expect("a size line");
    assert!(brotli > 300_000, "{brotli}");
}

#[tokio::test]
async fn the_server_sends_the_file_with_brotli_at_the_printed_size() {
    let stub = Stub::new("server");
    stub.wasm("release", &module(&pattern(60_000)));
    let out = stub.weave(&["--release"]);
    assert!(out.status.success(), "{}", stderr(&out));
    let (_, printed) = size_line(&stdout(&out)).expect("a size line");
    let br_bytes = fs::read(
        stub.package_dir()
            .join(stub.hash())
            .join("demo_page_bg.wasm.br"),
    )
    .expect("a .br file beside the wasm file");
    assert_eq!(br_bytes.len() as u64, printed);

    let app = App::new()
        .package("demo_page")
        .package_dir(stub.package_dir())
        .into_router();
    let request = Request::get(format!("/_weave/{}/demo_page_bg.wasm", stub.hash()))
        .header(ACCEPT_ENCODING, "br")
        .body(Body::empty())
        .unwrap();
    let response = app.oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()[CONTENT_ENCODING], "br");
    let sent = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    assert_eq!(sent.as_ref(), br_bytes.as_slice());
}

#[test]
fn a_browser_file_over_the_limit_warns_and_the_build_succeeds() {
    let stub = Stub::new("warn");
    stub.wasm("release", &module(&noise(400_000)));
    let out = stub.weave(&["--release"]);
    assert!(out.status.success(), "{}", stderr(&out));
    let (_, brotli) = size_line(&stdout(&out)).expect("a size line");
    assert!(
        brotli > 300_000,
        "the test file is over the limit: {brotli}"
    );
    let warning = stderr(&out);
    assert!(
        warning
            .lines()
            .any(|line| line.starts_with("weave:") && line.contains(DOCS)),
        "{warning}"
    );
}

#[test]
fn a_build_without_release_and_weave_dev_print_no_size_and_write_no_brotli_files() {
    let stub = Stub::new("no-size");
    stub.wasm("debug", &module(&pattern(60_000)));
    let out = stub.weave(&[]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(!stdout(&out).contains("browser file:"), "{}", stdout(&out));
    let folder = stub.package_dir().join(stub.hash());
    assert!(!folder.join("demo_page.js.br").exists());
    assert!(!folder.join("demo_page_bg.wasm.br").exists());

    let server = stub.dir.join("target/debug/demo-page");
    fs::create_dir_all(server.parent().unwrap()).unwrap();
    fs::write(&server, "#!/bin/sh\nexit 0\n").unwrap();
    fs::set_permissions(&server, fs::Permissions::from_mode(0o755)).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_weave"))
        .current_dir(&stub.dir)
        .env("CARGO", stub.dir.join("cargo"))
        .env_remove("WEAVE_PUBLIC_DIR")
        .env_remove("WEAVE_PKG_DIR")
        .env_remove("WEAVE_DEV_BUILD")
        .args(["dev", "--no-watch", "--manifest-path"])
        .arg(stub.dir.join("Cargo.toml"))
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(!stdout(&out).contains("browser file:"), "{}", stdout(&out));
    assert!(!stub.package_dir().join("demo_page.js.br").exists());
    assert!(!stub.package_dir().join("demo_page_bg.wasm.br").exists());
}

#[test]
fn brotli_files_are_made_after_wasm_opt() {
    let stub = Stub::new("after-opt");
    let before = module(&pattern(50_000));
    let after = module(&pattern(70_000));
    stub.wasm("release", &before);
    let after_path = stub.dir.join("after.wasm");
    fs::write(&after_path, &after).unwrap();

    let bin = stub.dir.join("bin");
    fs::create_dir_all(&bin).unwrap();
    let opt = bin.join("wasm-opt");
    fs::write(
        &opt,
        format!(
            "#!/bin/sh\nout=\"\"\nwhile [ $# -gt 0 ]; do\n  if [ \"$1\" = \"-o\" ]; then shift; out=\"$1\"; fi\n  shift\ndone\ncp '{}' \"$out\"\n",
            after_path.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&opt, fs::Permissions::from_mode(0o755)).unwrap();
    let path = std::env::var_os("PATH").unwrap_or_default();
    let mut joined = bin.into_os_string();
    joined.push(":");
    joined.push(path);

    let out = Command::new(env!("CARGO_BIN_EXE_weave"))
        .current_dir(&stub.dir)
        .env("CARGO", stub.dir.join("cargo"))
        .env("PATH", joined)
        .env_remove("WEAVE_PUBLIC_DIR")
        .env_remove("WEAVE_PKG_DIR")
        .env_remove("WEAVE_DEV_BUILD")
        .args([
            "build",
            "--release",
            "--wasm-opt",
            "require",
            "--manifest-path",
        ])
        .arg(stub.dir.join("Cargo.toml"))
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
    let published = fs::read(stub.browser_file()).unwrap();
    assert_eq!(published, after);
    let br_path = stub
        .package_dir()
        .join(stub.hash())
        .join("demo_page_bg.wasm.br");
    let br = fs::read(&br_path).unwrap();
    assert_eq!(decompress(&br), published);
    assert_eq!(br.len(), reference_bytes(&published).len());
    let (raw, brotli) = size_line(&stdout(&out)).expect("a size line");
    assert_eq!(raw, published.len() as u64);
    assert_eq!(brotli, br.len() as u64);
}
