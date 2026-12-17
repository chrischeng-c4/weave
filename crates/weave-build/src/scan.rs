//! Reads the route and island files of an app.

use std::fs;
use std::path::{Path, PathBuf};

use crate::route::{is_identifier, page_route, segment};

/// One page: a file below `src/routes`.
pub(crate) struct Page {
    pub(crate) module: String,
    pub(crate) file: PathBuf,
    pub(crate) pattern: String,
    /// The file has a function `action` for the form posts of the page.
    pub(crate) action: bool,
}

/// One folder below `src/routes`, or `src/routes` itself.
#[derive(Default)]
pub(crate) struct Folder {
    pub(crate) pages: Vec<Page>,
    pub(crate) folders: Vec<(String, Folder)>,
    pub(crate) layout: Option<PathBuf>,
    /// `_404.rs`. Only `src/routes` itself can have it.
    pub(crate) not_found: Option<PathBuf>,
    /// `_error.rs`. Only `src/routes` itself can have it.
    pub(crate) error: Option<PathBuf>,
}

/// One file below `src/islands` and the islands that it defines.
pub(crate) struct IslandFile {
    pub(crate) module: String,
    pub(crate) file: PathBuf,
    pub(crate) islands: Vec<String>,
}

/// One auto-discovered file below `src/server`.
pub(crate) struct ServerFile {
    pub(crate) module: String,
    pub(crate) file: PathBuf,
}

/// One discovered `#[server]` function and its descriptor path from the crate root.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct ServerFn {
    pub(crate) descriptor_path: String,
}

/// All `#[server]` functions discovered across the crate.
#[derive(Default)]
pub(crate) struct ServerScan {
    /// Files below `src/server/` to mount as `pub mod server { ... }` when
    /// `src/lib.rs` does not already declare `mod server`.
    pub(crate) server_modules: Vec<ServerFile>,
    /// Fully qualified paths to generated `__weave_server_fn_<name>` helpers.
    pub(crate) functions: Vec<ServerFn>,
}

type Named = Vec<(String, PathBuf)>;

/// The `.rs` files and the folders of one folder, in the order of their names.
fn entries(dir: &Path) -> Result<(Named, Named), String> {
    let listing = fs::read_dir(dir).map_err(|error| format!("{}: {error}", dir.display()))?;
    sorted_entries(dir, listing.map(|entry| entry.map(|item| item.path())))
}

fn sorted_entries(
    dir: &Path,
    paths: impl IntoIterator<Item = std::io::Result<PathBuf>>,
) -> Result<(Named, Named), String> {
    let mut files = Vec::new();
    let mut folders = Vec::new();
    for path in paths {
        let path = path.map_err(|error| format!("{}: {error}", dir.display()))?;
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        if path.is_dir() {
            // Keep every dot in a folder (including `[...rest]`) for route validation.
            folders.push((name.to_owned(), path));
        } else if let Some(stem) = name.strip_suffix(".rs") {
            files.push((stem.to_owned(), path));
        }
    }
    files.sort();
    folders.sort();
    Ok((files, folders))
}

fn at(path: &Path, error: &str) -> String {
    format!("{}: {error}", path.display())
}

pub(crate) fn routes(dir: &Path) -> Result<Folder, String> {
    if !dir.is_dir() {
        return Ok(Folder::default());
    }
    scan_folder(dir, &mut Vec::new())
}

fn scan_folder(dir: &Path, parents: &mut Vec<String>) -> Result<Folder, String> {
    let (files, folders) = entries(dir)?;
    let mut folder = Folder::default();
    for (stem, file) in files {
        if stem == "_layout" {
            folder.layout = Some(file);
            continue;
        }
        if stem == "_404" || stem == "_error" {
            if !parents.is_empty() {
                return Err(at(
                    &file,
                    "only `src/routes` itself can have `_404.rs` and `_error.rs`",
                ));
            }
            if stem == "_404" {
                folder.not_found = Some(file);
            } else {
                folder.error = Some(file);
            }
            continue;
        }
        if stem.starts_with('_') {
            continue;
        }
        let names: Vec<&str> = parents.iter().map(String::as_str).collect();
        let (pattern, leaf) = page_route(&names, &stem).map_err(|error| at(&file, &error))?;
        let source = fs::read_to_string(&file).map_err(|error| at(&file, &error.to_string()))?;
        let action = has_action(&source).map_err(|error| at(&file, &error))?;
        folder.pages.push(Page {
            module: leaf.module(),
            file,
            pattern,
            action,
        });
    }
    for (name, path) in folders {
        if name.starts_with('_') {
            continue;
        }
        let module = segment(&name).map_err(|error| at(&path, &error))?.module();
        parents.push(name);
        let child = scan_folder(&path, parents)?;
        parents.pop();
        folder.folders.push((module, child));
    }
    Ok(folder)
}

pub(crate) fn islands(dir: &Path) -> Result<Vec<IslandFile>, String> {
    if !dir.is_dir() {
        return Ok(Vec::new());
    }
    let (files, _) = entries(dir)?;
    let mut found = Vec::new();
    for (stem, file) in files {
        if !is_identifier(&stem) {
            return Err(at(
                &file,
                "the name of an island file must be a Rust identifier",
            ));
        }
        let source = fs::read_to_string(&file).map_err(|error| at(&file, &error.to_string()))?;
        let islands = island_names(&source).map_err(|error| at(&file, &error))?;
        found.push(IslandFile {
            module: stem,
            file,
            islands,
        });
    }
    Ok(found)
}

/// The names of the functions with `#[island]` at the top level of a file.
pub(crate) fn island_names(source: &str) -> Result<Vec<String>, String> {
    let file = syn::parse_file(source).map_err(|error| error.to_string())?;
    let mut names = Vec::new();
    for item in file.items {
        let syn::Item::Fn(function) = item else {
            continue;
        };
        let is_island = function.attrs.iter().any(|attribute| {
            attribute
                .path()
                .segments
                .last()
                .is_some_and(|last| last.ident == "island")
        });
        if is_island {
            names.push(function.sig.ident.to_string());
        }
    }
    Ok(names)
}

/// Whether a route file has the function `action` for the form posts of its
/// page: `pub async fn action` at the top level, or `pub use … action`.
///
/// A file that does not parse has none: the compiler then reports the error
/// of the file, which is a better message than one of this function.
pub(crate) fn has_action(source: &str) -> Result<bool, String> {
    let Ok(file) = syn::parse_file(source) else {
        return Ok(false);
    };
    let mut found = false;
    for item in &file.items {
        let (attrs, is_action) = match item {
            syn::Item::Fn(function) => (
                &function.attrs,
                matches!(function.vis, syn::Visibility::Public(_))
                    && function.sig.asyncness.is_some()
                    && function.sig.ident == "action",
            ),
            syn::Item::Use(import) => (
                &import.attrs,
                matches!(import.vis, syn::Visibility::Public(_)) && names_action(&import.tree),
            ),
            _ => continue,
        };
        if !is_action {
            continue;
        }
        if attrs
            .iter()
            .any(|attribute| attribute.path().is_ident("cfg"))
        {
            return Err(
                "`action` has `#[cfg]`: the generated code calls it on every build, so remove the `#[cfg]`"
                    .to_owned(),
            );
        }
        found = true;
    }
    Ok(found)
}

/// Whether a `use` tree brings in the name `action`.
fn names_action(tree: &syn::UseTree) -> bool {
    match tree {
        syn::UseTree::Path(path) => names_action(&path.tree),
        syn::UseTree::Name(name) => name.ident == "action",
        syn::UseTree::Rename(rename) => rename.rename == "action",
        syn::UseTree::Group(group) => group.items.iter().any(names_action),
        syn::UseTree::Glob(_) => false,
    }
}

/// Discovers `#[server]` functions across `src/routes`, `src/islands`,
/// `src/server/` (auto-mounted if not already declared in `src/lib.rs`), and
/// modules declared in `src/lib.rs`.
pub(crate) fn server_fns(
    src: &Path,
    routes: &Folder,
    islands: &[IslandFile],
) -> Result<ServerScan, String> {
    let mut scan = ServerScan::default();
    collect_route_server_fns("routes", routes, &mut scan.functions)?;
    for island in islands {
        let source = fs::read_to_string(&island.file)
            .map_err(|error| at(&island.file, &error.to_string()))?;
        let prefix = format!("islands::r#{}", island.module);
        collect_file_server_fns(&source, &prefix, &mut scan.functions);
    }

    let mut lib_declares_server = false;
    let lib_file = src.join("lib.rs");
    if lib_file.is_file() {
        let source =
            fs::read_to_string(&lib_file).map_err(|error| at(&lib_file, &error.to_string()))?;
        if let Ok(parsed) = syn::parse_file(&source) {
            lib_declares_server = parsed
                .items
                .iter()
                .any(|item| matches!(item, syn::Item::Mod(module) if module.ident == "server"));
            collect_items_and_submodules(&parsed.items, src, "crate", true, &mut scan.functions)?;
        }
    }

    let server_dir = src.join("server");
    if !lib_declares_server && !src.join("server.rs").is_file() && server_dir.is_dir() {
        let (files, _) = entries(&server_dir)?;
        for (stem, file) in files {
            if !is_identifier(&stem) {
                return Err(at(
                    &file,
                    "the name of a server module file must be a Rust identifier",
                ));
            }
            let source =
                fs::read_to_string(&file).map_err(|error| at(&file, &error.to_string()))?;
            let prefix = format!("server::r#{stem}");
            collect_file_server_fns(&source, &prefix, &mut scan.functions);
            scan.server_modules.push(ServerFile { module: stem, file });
        }
    }

    scan.functions.sort();
    scan.functions.dedup();
    Ok(scan)
}

fn collect_route_server_fns(
    prefix: &str,
    folder: &Folder,
    out: &mut Vec<ServerFn>,
) -> Result<(), String> {
    for page in &folder.pages {
        let source =
            fs::read_to_string(&page.file).map_err(|error| at(&page.file, &error.to_string()))?;
        let module_prefix = format!("{prefix}::r#{}", page.module);
        collect_file_server_fns(&source, &module_prefix, out);
    }
    for (name, child) in &folder.folders {
        collect_route_server_fns(&format!("{prefix}::r#{name}"), child, out)?;
    }
    Ok(())
}

fn collect_file_server_fns(source: &str, prefix: &str, out: &mut Vec<ServerFn>) {
    let Ok(parsed) = syn::parse_file(source) else {
        return;
    };
    collect_inline_server_fns(&parsed.items, prefix, out);
}

fn collect_inline_server_fns(items: &[syn::Item], prefix: &str, out: &mut Vec<ServerFn>) {
    for item in items {
        match item {
            syn::Item::Fn(function) if !is_non_ssr_cfg(&function.attrs) => {
                if has_server_attr(&function.attrs) {
                    out.push(ServerFn {
                        descriptor_path: format!(
                            "{prefix}::__weave_server_fn_{}",
                            function.sig.ident
                        ),
                    });
                }
            }
            syn::Item::Mod(module) if !is_non_ssr_cfg(&module.attrs) => {
                if let Some((_, inline)) = &module.content {
                    let next = format!("{prefix}::r#{}", module.ident);
                    collect_inline_server_fns(inline, &next, out);
                }
            }
            _ => {}
        }
    }
}

fn collect_items_and_submodules(
    items: &[syn::Item],
    base_dir: &Path,
    prefix: &str,
    is_crate_root: bool,
    out: &mut Vec<ServerFn>,
) -> Result<(), String> {
    for item in items {
        match item {
            syn::Item::Fn(function) if !is_non_ssr_cfg(&function.attrs) => {
                if has_server_attr(&function.attrs) {
                    out.push(ServerFn {
                        descriptor_path: format!(
                            "{prefix}::__weave_server_fn_{}",
                            function.sig.ident
                        ),
                    });
                }
            }
            syn::Item::Mod(module) if !is_non_ssr_cfg(&module.attrs) => {
                let name = module.ident.to_string();
                if is_crate_root && matches!(name.as_str(), "routes" | "islands") {
                    continue;
                }
                let next_prefix = format!("{prefix}::r#{name}");
                if let Some((_, inline)) = &module.content {
                    collect_items_and_submodules(
                        inline,
                        &base_dir.join(&name),
                        &next_prefix,
                        false,
                        out,
                    )?;
                } else if let Some((file, child_dir)) =
                    resolve_mod_file(base_dir, &name, &module.attrs)
                {
                    let source =
                        fs::read_to_string(&file).map_err(|error| at(&file, &error.to_string()))?;
                    if let Ok(parsed) = syn::parse_file(&source) {
                        collect_items_and_submodules(
                            &parsed.items,
                            &child_dir,
                            &next_prefix,
                            false,
                            out,
                        )?;
                    }
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn resolve_mod_file(
    base_dir: &Path,
    name: &str,
    attrs: &[syn::Attribute],
) -> Option<(PathBuf, PathBuf)> {
    for attr in attrs {
        if attr.path().is_ident("path")
            && let syn::Meta::NameValue(nv) = &attr.meta
            && let syn::Expr::Lit(syn::ExprLit {
                lit: syn::Lit::Str(lit),
                ..
            }) = &nv.value
        {
            let file = base_dir.join(lit.value());
            if file.is_file() {
                let dir = file.parent().unwrap_or(base_dir).to_path_buf();
                return Some((file, dir));
            }
        }
    }
    let flat = base_dir.join(format!("{name}.rs"));
    if flat.is_file() {
        return Some((flat, base_dir.join(name)));
    }
    let nested = base_dir.join(name).join("mod.rs");
    if nested.is_file() {
        return Some((nested, base_dir.join(name)));
    }
    None
}

fn has_server_attr(attrs: &[syn::Attribute]) -> bool {
    attrs.iter().any(|attr| {
        attr.path()
            .segments
            .last()
            .is_some_and(|last| last.ident == "server")
    })
}

fn is_non_ssr_cfg(attrs: &[syn::Attribute]) -> bool {
    attrs.iter().any(|attr| {
        if !attr.path().is_ident("cfg") {
            return false;
        }
        let text = attr
            .meta
            .require_list()
            .map(|list| list.tokens.to_string())
            .unwrap_or_default();
        text.contains("test")
            || text.contains("wasm32")
            || text.contains("not (feature = \"ssr\")")
            || text.contains("not(feature = \"ssr\")")
    })
}

#[cfg(test)]
mod tests {
    use super::{Folder, IslandFile, Page, entries, has_action, island_names, server_fns};
    use std::path::Path;

    #[cfg(unix)]
    #[test]
    fn non_utf8_names_do_not_hide_valid_routes_or_change_their_order() {
        use std::os::unix::ffi::OsStrExt as _;
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        // Some file systems reject such names before they can be read back.
        let invalid = std::ffi::OsStr::from_bytes(b"invalid-\xff.rs");
        let paths = [
            Ok(dir.join("scan.rs")),
            Ok(dir.join(invalid)),
            Ok(dir.join("lib.rs")),
        ];
        let (files, folders) = super::sorted_entries(&dir, paths).unwrap();
        assert_eq!(
            files,
            [
                ("lib".into(), dir.join("lib.rs")),
                ("scan".into(), dir.join("scan.rs"))
            ]
        );
        assert!(folders.is_empty());
    }

    #[test]
    fn a_read_error_after_a_valid_entry_cannot_publish_a_partial_listing() {
        let dir = Path::new("routes");
        let paths = [
            Ok(dir.join("help.rs")),
            Err(std::io::Error::other("interrupted listing")),
        ];
        assert_eq!(
            super::sorted_entries(dir, paths).unwrap_err(),
            "routes: interrupted listing"
        );
    }

    #[test]
    fn an_unreadable_folder_or_disappearing_file_reports_its_path() {
        let manifest = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
        assert!(
            entries(&manifest)
                .unwrap_err()
                .starts_with(&manifest.display().to_string())
        );

        // A file may be moved or removed between discovery and the server pass.
        let src = manifest.parent().unwrap().join("src");
        let file = src.join("routes/removed.rs");
        let routes = Folder {
            pages: vec![Page {
                module: "removed".into(),
                file: file.clone(),
                pattern: "/removed".into(),
                action: false,
            }],
            ..Folder::default()
        };
        let error = server_fns(&src, &routes, &[]).err().expect("missing route");
        assert!(error.starts_with(&file.display().to_string()), "{error}");
        let file = src.join("islands/removed.rs");
        let island = IslandFile {
            module: "removed".into(),
            file: file.clone(),
            islands: vec!["Counter".into()],
        };
        let error = server_fns(&src, &Folder::default(), &[island])
            .err()
            .expect("missing island");
        assert!(error.starts_with(&file.display().to_string()), "{error}");
    }

    #[test]
    fn finds_the_action_function() {
        let source = "pub async fn page() {}\npub async fn action(request: PageRequest) -> PageResult { todo!() }\n";
        assert_eq!(has_action(source), Ok(true));
        assert_eq!(has_action("pub async fn page() {}"), Ok(false));
    }

    #[test]
    fn finds_a_reexported_action() {
        assert_eq!(has_action("pub use shared::action;"), Ok(true));
        assert_eq!(has_action("pub use shared::{page, action};"), Ok(true));
        assert_eq!(has_action("pub use shared::save as action;"), Ok(true));
        assert_eq!(has_action("pub use shared::other;"), Ok(false));
    }

    #[test]
    fn rejects_a_cfg_gated_action() {
        let source = "#[cfg(feature = \"ssr\")]\npub async fn action() {}\n";
        assert!(has_action(source).is_err());
        assert!(has_action("#[cfg(test)]\npub use shared::action;").is_err());
        // A `#[cfg]` on another function is fine.
        assert_eq!(has_action("#[cfg(test)]\nfn helper() {}"), Ok(false));
    }

    #[test]
    fn ignores_a_private_action() {
        assert_eq!(has_action("async fn action() {}"), Ok(false));
        assert_eq!(has_action("pub(crate) async fn action() {}"), Ok(false));
        assert_eq!(has_action("pub fn action() {}"), Ok(false));
        assert_eq!(has_action("use shared::action;"), Ok(false));
        // The file does not parse: the compiler reports it.
        assert_eq!(has_action("pub async fn action("), Ok(false));
    }

    #[test]
    fn finds_island_functions() {
        let source = "use weave::island;\n#[island]\npub fn Counter(initial: i32) -> View { todo!() }\n#[weave::island]\nfn Other() -> View { todo!() }\nfn helper() {}\n";
        assert_eq!(
            island_names(source),
            Ok(vec!["Counter".to_owned(), "Other".to_owned()])
        );
    }

    #[test]
    fn a_syntax_error_is_reported() {
        assert!(island_names("fn (").is_err());
    }

    #[test]
    fn discovers_server_fns_across_src() {
        let dir =
            std::env::temp_dir().join(format!("weave-build-server-scan-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src/routes")).unwrap();
        std::fs::create_dir_all(dir.join("src/server")).unwrap();
        std::fs::write(
            dir.join("src/lib.rs"),
            "pub mod api;\n#[server]\npub async fn root_fn() -> Result<(), ServerFnError> { Ok(()) }\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("src/api.rs"),
            "#[weave::server(path = \"/api/ping\")]\npub async fn ping() -> Result<(), ServerFnError> { Ok(()) }\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("src/server/todos.rs"),
            "#[server]\npub async fn add() -> Result<(), ServerFnError> { Ok(()) }\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("src/routes/index.rs"),
            "pub async fn page() {}\n#[server]\npub async fn on_route() -> Result<(), ServerFnError> { Ok(()) }\n",
        )
        .unwrap();

        let routes = super::routes(&dir.join("src/routes")).unwrap();
        let islands = super::islands(&dir.join("src/islands")).unwrap();
        let scan = super::server_fns(&dir.join("src"), &routes, &islands).unwrap();
        assert_eq!(scan.server_modules.len(), 1);
        assert_eq!(scan.server_modules[0].module, "todos");
        let paths: Vec<&str> = scan
            .functions
            .iter()
            .map(|f| f.descriptor_path.as_str())
            .collect();
        assert_eq!(
            paths,
            vec![
                "crate::__weave_server_fn_root_fn",
                "crate::r#api::__weave_server_fn_ping",
                "routes::r#index::__weave_server_fn_on_route",
                "server::r#todos::__weave_server_fn_add",
            ]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
