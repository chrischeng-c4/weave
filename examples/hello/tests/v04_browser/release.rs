//! The package that `weave build --release --wasm-opt require` makes: the
//! browser loads it from its hash folder, and the islands hydrate and react.
//! It needs `wasm-opt` of binaryen in `PATH`.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use weave::{Csp, Security};

use super::{start, wait_hydrated};

/// Builds `hello` with the CLI of this checkout, in a target folder of its own.
fn release_pkg_dir() -> &'static Path {
    static PKG: OnceLock<PathBuf> = OnceLock::new();
    PKG.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let target = std::env::var_os("CARGO_TARGET_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/tmp/cargo-target/weave/v04"));
        let output = target.join("release-package");
        let status = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
            .current_dir(&root)
            .env("CARGO_TARGET_DIR", &output)
            .args(["run", "--locked", "-p", "weave-cli", "--target-dir"])
            .arg(&target)
            .args(["--", "build", "--release", "--locked"])
            .args(["--wasm-opt", "require"])
            .args(["--manifest-path", "examples/hello/Cargo.toml"])
            // The paths that the build prints would break the line of the test
            // result, which `scripts/check-browser.py` reads.
            .stdout(std::process::Stdio::null())
            .status()
            .expect("run weave build");
        assert!(status.success(), "weave build --release failed");
        output.join("weave/hello/pkg")
    })
}

async fn hydrates_and_reacts(prefix: &str) {
    let manifest = std::fs::read_to_string(release_pkg_dir().join("weave-manifest.json"))
        .expect("the manifest of the build");
    let (_, rest) = manifest.split_once("\"hash\":\"").expect("a hash");
    let hash = &rest[..16];

    let mut app = hello::app()
        .security(Security::new().csp(Csp::new()))
        .package_dir(release_pkg_dir());
    if !prefix.is_empty() {
        app = app.base_path_nested(prefix);
    }
    let (_server, page, _gate) = start(app, &format!("{prefix}/v04"), false).await;
    wait_hydrated(&page).await;
    page.click("#hydrate-bump").await;
    page.wait_for(
        "the optimized island reacts",
        "document.getElementById('hydrate-bump')?.textContent === 'Count: 1'",
    )
    .await;
    page.click("#shared-inc").await;
    page.wait_for(
        "two optimized islands share a signal",
        "document.getElementById('receiver-val')?.textContent === '1'",
    )
    .await;
    page.expect(
        "the files of the hash folder",
        &format!(
            "['hello.js', 'hello_bg.wasm'].every(file => performance.getEntriesByType('resource')\
             .some(e => e.name.endsWith('{prefix}/_weave/{hash}/' + file)))"
        ),
    )
    .await;
    page.ensure(page.console().is_empty(), "no browser console errors")
        .await;
    page.ensure(page.violations().is_empty(), "no violation")
        .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn an_optimized_release_package_hydrates_at_the_root_and_under_a_base_path() {
    hydrates_and_reacts("").await;
    hydrates_and_reacts("/team").await;
}
