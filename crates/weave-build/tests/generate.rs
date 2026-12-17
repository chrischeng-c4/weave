//! Integration tests for `weave_build::generate_to_string`, route/island/server_fn
//! scanning, and code emission.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use weave_build::generate_to_string;

struct TempApp(PathBuf);

impl TempApp {
    fn new(label: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "weave-build-test-{label}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn write(&self, rel: &str, content: &str) {
        let path = self.0.join(rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, content).unwrap();
    }

    fn root(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempApp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn generates_routes_layouts_actions_islands_and_server_fns() {
    let app = TempApp::new("full");
    app.write("src/lib.rs", "weave::app!();\n");
    app.write("src/routes/_layout.rs", "pub fn layout() {}\n");
    app.write("src/routes/_404.rs", "pub fn page() {}\n");
    app.write("src/routes/_error.rs", "pub fn page() {}\n");
    app.write("src/routes/_ignored.rs", "pub fn helper() {}\n");
    app.write("src/routes/.hidden.rs", "pub fn hidden() {}\n");
    app.write("src/routes/README.txt", "not rust\n");
    app.write(
        "src/routes/index.rs",
        "pub async fn page() {}\npub async fn action() {}\n",
    );
    app.write("src/routes/posts/_layout.rs", "pub fn layout() {}\n");
    app.write("src/routes/posts/[id].rs", "pub fn page() {}\n");
    app.write("src/routes/_private/secret.rs", "pub fn page() {}\n");
    app.write(
        "src/islands/counter.rs",
        "#[weave::island]\npub fn counter() {}\n#[island]\npub fn timer() {}\n",
    );
    app.write(
        "src/server/tasks.rs",
        "#[weave::server]\npub async fn add_task() {}\n#[server]\npub async fn delete_task() {}\n",
    );

    let code = generate_to_string(app.root(), "demo_app").unwrap();

    assert!(code.contains(".package(\"demo_app\")"), "{code}");
    assert!(code.contains("pub mod r#_layout;"), "{code}");
    assert!(code.contains("pub mod r#_404;"), "{code}");
    assert!(code.contains("pub mod r#_error;"), "{code}");
    assert!(
        code.contains(".layout(routes::r#_layout::layout)"),
        "{code}"
    );
    assert!(code.contains(".not_found(routes::r#_404::page)"), "{code}");
    assert!(code.contains(".error(routes::r#_error::page)"), "{code}");
    assert!(
        code.contains(".page(\"/\", routes::r#index::page"),
        "{code}"
    );
    assert!(
        code.contains(".action(\"/\", routes::r#index::action)"),
        "{code}"
    );
    assert!(
        code.contains("routes::r#posts::r#_layout::layout"),
        "{code}"
    );
    assert!(code.contains(".page(\"/posts/{id}\""), "{code}");
    assert!(!code.contains("_ignored"), "{code}");
    assert!(!code.contains("secret"), "{code}");
    assert!(!code.contains("hidden"), "{code}");

    // Islands & table.
    assert!(code.contains("name: \"counter\""), "{code}");
    assert!(code.contains("name: \"timer\""), "{code}");
    assert!(code.contains("pub fn __weave_start()"), "{code}");
    assert!(code.contains(".with_islands()"), "{code}");

    // Auto-discovered server modules & server_fn registration.
    assert!(code.contains("pub mod server {"), "{code}");
    assert!(code.contains("pub mod r#tasks;"), "{code}");
    assert!(
        code.contains(".server_fn(server::r#tasks::__weave_server_fn_add_task())"),
        "{code}"
    );
    assert!(
        code.contains(".server_fn(server::r#tasks::__weave_server_fn_delete_task())"),
        "{code}"
    );
}

#[test]
fn empty_app_without_routes_or_islands_generates_valid_skeleton() {
    let app = TempApp::new("empty");
    app.write("src/lib.rs", "");
    let code = generate_to_string(app.root(), "empty_app").unwrap();
    assert!(code.contains(".package(\"empty_app\")"), "{code}");
    assert!(!code.contains(".with_islands()"), "{code}");
    assert!(code.contains("pub static ISLANDS: &[::weave::IslandEntry] = &[\n];"));
    assert!(!code.contains("pub mod server {"));
}

#[test]
fn rejects_nested_404_and_error_and_invalid_syntax() {
    let app = TempApp::new("nested-404");
    app.write("src/routes/sub/_404.rs", "pub fn page() {}\n");
    let err = generate_to_string(app.root(), "bad").unwrap_err();
    assert!(err.contains("_404.rs"), "{err}");

    let app2 = TempApp::new("nested-error");
    app2.write("src/routes/sub/_error.rs", "pub fn page() {}\n");
    let err = generate_to_string(app2.root(), "bad").unwrap_err();
    assert!(err.contains("_error.rs"), "{err}");

    let app3 = TempApp::new("cfg-action");
    app3.write(
        "src/routes/index.rs",
        "#[cfg(feature = \"other\")]\npub fn action() {}\n",
    );
    let code = generate_to_string(app3.root(), "cfg_app").unwrap();
    assert!(!code.contains(".action("), "{code}");

    let app4 = TempApp::new("bad-island-syntax");
    app4.write("src/islands/broken.rs", "#[island] pub fn (");
    let err = generate_to_string(app4.root(), "bad").unwrap_err();
    assert!(err.contains("broken.rs"), "{err}");

    let app5 = TempApp::new("bad-route-name");
    app5.write("src/routes/[bad-name].rs", "pub fn page() {}\n");
    let err = generate_to_string(app5.root(), "bad").unwrap_err();
    assert!(err.contains("[bad-name].rs"), "{err}");
}

#[test]
fn respects_explicit_mod_server_in_lib_rs_and_discovers_server_fns_in_submodules() {
    let app = TempApp::new("manual-server");
    app.write("src/lib.rs", "pub mod server;\nweave::app!();\n");
    app.write("src/server.rs", "#[server]\npub async fn ping() {}\n");
    app.write(
        "src/routes/index.rs",
        "#[weave::server]\npub async fn route_rpc() {}\npub fn page() {}\n",
    );
    app.write(
        "src/islands/widget.rs",
        "#[island]\npub fn widget() {}\n#[server]\npub async fn island_rpc() {}\n",
    );

    let code = generate_to_string(app.root(), "manual_app").unwrap();
    // Must not emit a duplicate `pub mod server {` when lib.rs already declares it.
    assert!(!code.contains("pub mod server {"), "{code}");
    assert!(
        code.contains("__weave_server_fn_ping()"),
        "expected server.rs server_fn: {code}"
    );
    assert!(
        code.contains("__weave_server_fn_route_rpc()"),
        "expected route server_fn: {code}"
    );
    assert!(
        code.contains("__weave_server_fn_island_rpc()"),
        "expected island server_fn: {code}"
    );
}

#[test]
fn rejects_non_identifier_island_and_server_files() {
    let app = TempApp::new("bad-island-name");
    app.write("src/islands/123-bad.rs", "#[island]\npub fn x() {}\n");
    let err = generate_to_string(app.root(), "bad").unwrap_err();
    assert!(err.contains("Rust identifier"), "{err}");

    let app2 = TempApp::new("bad-server-name");
    app2.write("src/server/123-bad.rs", "#[server]\npub async fn x() {}\n");
    let err = generate_to_string(app2.root(), "bad").unwrap_err();
    assert!(err.contains("Rust identifier"), "{err}");
}

#[test]
fn discovers_server_fns_in_inline_path_and_nested_modules_and_skips_non_ssr() {
    let app = TempApp::new("nested-mods");
    app.write(
        "src/lib.rs",
        r#"
pub mod routes;
pub mod islands;
pub mod inline_mod {
    #[server]
    pub async fn inside_inline() {}
    #[cfg(test)]
    #[server]
    pub async fn skipped_test() {}
    #[cfg(target_arch = "wasm32")]
    #[server]
    pub async fn skipped_wasm() {}
    #[cfg(not(feature = "ssr"))]
    #[server]
    pub async fn skipped_non_ssr() {}
}
#[path = "custom_rpc.rs"]
pub mod custom;
pub mod nested;
"#,
    );
    app.write(
        "src/custom_rpc.rs",
        "#[server]\npub async fn from_path_attr() {}\n",
    );
    app.write(
        "src/nested/mod.rs",
        "#[server]\npub async fn from_nested_mod() {}\n",
    );
    app.write(
        "src/routes/index.rs",
        r#"
pub use shared::*;
pub fn page() {}
pub mod helper {
    #[server]
    pub async fn route_inner() {}
}
"#,
    );

    let code = generate_to_string(app.root(), "nested_app").unwrap();
    assert!(!code.contains(".action("), "{code}");
    assert!(
        code.contains("crate::r#inline_mod::__weave_server_fn_inside_inline()"),
        "{code}"
    );
    assert!(
        code.contains("crate::r#custom::__weave_server_fn_from_path_attr()"),
        "{code}"
    );
    assert!(
        code.contains("crate::r#nested::__weave_server_fn_from_nested_mod()"),
        "{code}"
    );
    assert!(
        code.contains("routes::r#index::r#helper::__weave_server_fn_route_inner()"),
        "{code}"
    );
    assert!(!code.contains("skipped_test"), "{code}");
    assert!(!code.contains("skipped_wasm"), "{code}");
    assert!(!code.contains("skipped_non_ssr"), "{code}");
}
