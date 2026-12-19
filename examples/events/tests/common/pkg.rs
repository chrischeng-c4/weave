//! Builds the browser package of an example, one time for each test program.

use std::path::PathBuf;
use std::process::Command;

use wasm_bindgen_cli_support::Bindgen;

/// Builds `package` for `wasm32-unknown-unknown` and gives the folder with its
/// JavaScript and WebAssembly.
pub fn build(package: &str) -> PathBuf {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let target = std::env::var_os("CARGO_TARGET_DIR").map_or_else(
        || PathBuf::from("/tmp/cargo-target/weave/events"),
        PathBuf::from,
    );
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let status = Command::new(cargo)
        .current_dir(root)
        .args(["build", "--locked", "-p", package, "--lib"])
        .args(["--target", "wasm32-unknown-unknown"])
        .args(["--no-default-features", "--features", "hydrate"])
        .arg("--target-dir")
        .arg(&target)
        .status()
        .expect("cargo starts");
    assert!(
        status.success(),
        "the WebAssembly of {package} does not build"
    );

    let folder = target.join("weave").join(package).join("pkg");
    std::fs::create_dir_all(&folder).expect("the package folder");
    // A manifest of `weave build` in this folder would hide the plain names.
    let _ = std::fs::remove_file(folder.join("weave-manifest.json"));
    Bindgen::new()
        .input_path(target.join(format!("wasm32-unknown-unknown/debug/{package}.wasm")))
        .web(true)
        .expect("the web target")
        .out_name(package)
        .typescript(false)
        .generate(&folder)
        .expect("wasm-bindgen runs");
    folder
}
