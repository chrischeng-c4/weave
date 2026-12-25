//! The output of `weave build --static` in a real browser, from a file server
//! that does not use the router of weave (ADR 0021). Run with:
//! `cargo test -p guide --test static_site -- --include-ignored`

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use axum::Router;
use axum::extract::Request;
use axum::http::StatusCode;
use axum::http::header::CONTENT_TYPE;
use axum::middleware::{self, Next};
use axum::response::IntoResponse;
use tokio::sync::watch;
use weave_browser_test::{Page, TestServer};

/// Sends the files of `root` below `prefix`, and nothing else.
fn file_server(root: PathBuf, prefix: &'static str) -> Router {
    Router::new().fallback(move |request: Request| {
        let root = root.clone();
        async move {
            let path = request.uri().path();
            let Some(path) = path.strip_prefix(prefix) else {
                return StatusCode::NOT_FOUND.into_response();
            };
            let mut file = root.join(path.trim_start_matches('/'));
            if file.is_dir() {
                file = file.join("index.html");
            }
            let kind = match file.extension().and_then(|kind| kind.to_str()) {
                Some("html") => "text/html",
                Some("js") => "text/javascript",
                Some("wasm") => "application/wasm",
                Some("css") => "text/css",
                _ => "application/octet-stream",
            };
            match std::fs::read(file) {
                Ok(bytes) => ([(CONTENT_TYPE, kind)], bytes).into_response(),
                Err(_) => StatusCode::NOT_FOUND.into_response(),
            }
        }
    })
}

fn workspace() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("the workspace")
}

fn cargo() -> Command {
    let mut command = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    command.current_dir(workspace());
    command
}

/// A folder that is removed at the end.
struct Temp(PathBuf);

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Runs `weave build --static` for the guide into a new folder.
fn build(name: &str) -> Temp {
    let temp = Temp(
        std::env::temp_dir().join(format!("weave-guide-static-{name}-{}", std::process::id())),
    );
    std::fs::create_dir(&temp.0).expect("a new folder");
    let status = cargo()
        .args([
            "run",
            "--locked",
            "-p",
            "weave-cli",
            "--",
            "build",
            "--locked",
        ])
        .args([
            "--manifest-path",
            "examples/guide/Cargo.toml",
            "--static",
            "--out",
        ])
        .arg(temp.0.join("site"))
        // On standard output it would break the line of this test, which
        // `scripts/check-browser.py` reads.
        .stdout(Stdio::null())
        .status()
        .expect("cargo runs");
    assert!(status.success(), "weave build --static failed");
    temp
}

/// The package folder of `weave build`.
fn package_dir() -> PathBuf {
    let output = cargo()
        .args(["metadata", "--locked", "--no-deps", "--format-version", "1"])
        .output()
        .expect("cargo metadata");
    let metadata: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON");
    let target = metadata["target_directory"].as_str().expect("the folder");
    Path::new(target).join("weave/guide/pkg")
}

/// Waits until the island of `/controls` has its listeners. A click before
/// that is lost.
async fn island_ready(page: &Page) {
    page.wait_for(
        "the island is ready",
        "document.getElementById('toggle')?.dataset.hydrated === 'true'",
    )
    .await;
}

/// The island of `/controls` answers a click, and the policy blocks nothing.
async fn island_works(root: &Path, prefix: &'static str) {
    let server = TestServer::start(file_server(root.to_owned(), prefix)).await;
    let page = Page::open().await;
    page.goto(&server.url(&format!("{prefix}/controls/"))).await;
    page.expect(
        "a policy",
        "document.querySelector('meta[http-equiv=content-security-policy]')",
    )
    .await;
    island_ready(&page).await;
    page.click("#toggle").await;
    page.wait_for(
        "the island answers",
        "document.getElementById('toggle').disabled",
    )
    .await;
    assert!(page.violations().is_empty(), "{}", page.describe().await);
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_island_works_from_a_file_server() {
    let built = build("root");
    island_works(&built.0.join("site"), "").await;

    // The same app under a base path, from the package that was built.
    let under = built.0.join("under");
    guide::app()
        .site(guide::site::site())
        .security(guide::security::security())
        .static_site(guide::export::static_site())
        .package_dir(package_dir())
        .public_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("public"))
        .base_path("/guide")
        .export(&under)
        .await
        .expect("the export");
    island_works(&under, "/guide").await;
}

/// The style sheet of `page` has a hashed name, and the browser applies it.
async fn style_sheet_applies(page: &Page, prefix: &str) {
    page.expect(
        "a hashed name",
        &format!(
            "/^{prefix}\\/style\\.[0-9a-f]{{16}}\\.css$/.test(document.querySelector('link[rel=stylesheet]').getAttribute('href'))"
        ),
    )
    .await;
    page.wait_for(
        "the style sheet applies",
        "getComputedStyle(document.querySelector('nav a')).marginRight === '16px'",
    )
    .await;
}

/// The island keeps the plain name, as the server wrote it.
async fn island_link_is_plain(page: &Page, prefix: &str) {
    island_ready(page).await;
    page.click("#toggle").await;
    page.wait_for(
        "the island answers",
        "document.getElementById('toggle').disabled",
    )
    .await;
    page.expect(
        "the plain name",
        &format!("document.getElementById('sheet').getAttribute('href') === '{prefix}/style.css'"),
    )
    .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_style_sheet_loads_by_its_hashed_name() {
    let built = build("assets");

    let app = guide::app()
        .site(guide::site::site())
        .security(guide::security::security())
        .package_dir(package_dir())
        .public_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("public"));
    let server = TestServer::start(app.into_router()).await;
    let page = Page::open().await;
    page.goto(&server.url("/controls")).await;
    style_sheet_applies(&page, "").await;
    island_link_is_plain(&page, "").await;

    let files = TestServer::start(file_server(built.0.join("site"), "")).await;
    let page = Page::open().await;
    page.goto(&files.url("/controls/")).await;
    style_sheet_applies(&page, "").await;
    island_link_is_plain(&page, "").await;
    assert!(page.violations().is_empty(), "{}", page.describe().await);
}

/// What the README says: the island does not get a click that came before it
/// took over. The `.wasm` file waits, so the order is always the same.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_click_before_the_island_is_ready_is_lost() {
    let _built = build("early");
    let (open, gate) = watch::channel(false);
    let app = guide::app()
        .security(guide::security::security())
        .package_dir(package_dir());
    let router =
        app.into_router()
            .layer(middleware::from_fn(move |request: Request, next: Next| {
                let mut gate = gate.clone();
                async move {
                    if request.uri().path().ends_with(".wasm") {
                        gate.wait_for(|open| *open).await.expect("the gate lives");
                    }
                    next.run(request).await
                }
            }));
    let server = TestServer::start(router).await;
    let page = Page::open().await;
    page.goto(&server.url("/controls")).await;
    page.expect(
        "no island yet",
        "!document.getElementById('toggle').dataset.hydrated",
    )
    .await;
    page.click("#toggle").await;

    open.send(true).expect("the server waits");
    island_ready(&page).await;
    // A replay of the click would be in a later task of the page.
    tokio::time::sleep(Duration::from_millis(100)).await;
    page.expect(
        "the early click is lost",
        "!document.getElementById('toggle').disabled",
    )
    .await;
    page.click("#toggle").await;
    page.wait_for(
        "the island answers",
        "document.getElementById('toggle').disabled",
    )
    .await;
}
