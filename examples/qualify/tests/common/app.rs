//! What the browser tests of `qualify` share.

use std::path::PathBuf;
use std::sync::OnceLock;

use qualify::server::{Options, server};
use weave::App;
use weave_browser_test::Page;

#[path = "../../../events/tests/common/pkg.rs"]
mod pkg;

/// The app with this version and this script for the head of `/version`, and
/// with the browser package of this checkout.
pub fn app(version: &str, version_script: Option<&'static str>) -> App {
    static PKG: OnceLock<PathBuf> = OnceLock::new();
    let folder = PKG.get_or_init(|| pkg::build("qualify")).clone();
    server(Options {
        version: Some(version.to_owned()),
        version_script,
    })
    .package_dir(folder)
}

/// Waits until the element `id` has exactly this text.
pub async fn text(page: &Page, id: &str, text: &str) {
    page.wait_for(
        &format!("`{text}` in #{id}"),
        &format!("document.getElementById('{id}')?.textContent === '{text}'"),
    )
    .await;
}
