//! A real browser reads the web manifest of the guide (ADR 0025). Run with:
//! `cargo test -p guide --test web_app -- --include-ignored`

use std::path::Path;

use weave_browser_test::{Page, TestServer};

/// The browser reads the manifest without an error and would install the app.
async fn installable(prefix: &str) {
    let mut app = guide::app()
        .site(guide::site::site())
        .security(guide::security::security())
        .web_app(guide::web_app::web_app())
        .public_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("public"));
    if !prefix.is_empty() {
        app = app.base_path_nested(prefix);
    }
    let server = TestServer::start(app.into_router()).await;
    let page = Page::open().await;
    page.goto(&server.url(&format!("{prefix}/docs"))).await;

    let manifest = page.app_manifest().await;
    assert_eq!(
        manifest["url"],
        server.url(&format!("{prefix}/manifest.webmanifest")),
        "{manifest}"
    );
    assert_eq!(manifest["errors"], serde_json::json!([]), "{manifest}");
    let data: serde_json::Value =
        serde_json::from_str(manifest["data"].as_str().expect("the text")).expect("JSON");
    assert_eq!(data["name"], "Weave guide");
    assert_eq!(data["icons"].as_array().map(Vec::len), Some(3));

    let errors = page.installability_errors().await;
    assert_eq!(errors, serde_json::json!([]), "{errors}");

    // Each icon is an image that the browser can decode under the policy.
    for icon in data["icons"].as_array().expect("icons") {
        let source = icon["src"].as_str().expect("src");
        let size = page
            .eval(&format!(
                "(async()=>{{const i=new Image();i.src={source:?};await i.decode();\
                 return `${{i.naturalWidth}}x${{i.naturalHeight}}`}})()"
            ))
            .await;
        assert_eq!(size, icon["sizes"], "{source}");
    }
    assert!(page.violations().is_empty(), "{}", page.describe().await);
}

#[tokio::test]
// Only Chromium: `app_manifest` and `installability_errors` have no command in Firefox.
#[ignore = "needs Chromium"]
async fn the_browser_would_install_the_guide() {
    installable("").await;
    installable("/guide").await;
}
