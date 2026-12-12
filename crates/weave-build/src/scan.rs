//! Reads the route and island files of an app.

use std::fs;
use std::path::{Path, PathBuf};

use crate::route::{is_identifier, pattern, segment};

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

type Named = Vec<(String, PathBuf)>;

/// The `.rs` files and the folders of one folder, in the order of their names.
fn entries(dir: &Path) -> Result<(Named, Named), String> {
    let mut files = Vec::new();
    let mut folders = Vec::new();
    let listing = fs::read_dir(dir).map_err(|error| format!("{}: {error}", dir.display()))?;
    for entry in listing {
        let path = entry
            .map_err(|error| format!("{}: {error}", dir.display()))?
            .path();
        let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) else {
            continue;
        };
        if stem.starts_with('.') {
            continue;
        }
        if path.is_dir() {
            folders.push((stem.to_owned(), path));
        } else if path.extension().is_some_and(|extension| extension == "rs") {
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
        let pattern = pattern(&names, &stem).map_err(|error| at(&file, &error))?;
        let module = segment(&stem).map_err(|error| at(&file, &error))?.module();
        let source = fs::read_to_string(&file).map_err(|error| at(&file, &error.to_string()))?;
        let action = has_action(&source).map_err(|error| at(&file, &error))?;
        folder.pages.push(Page {
            module,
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

#[cfg(test)]
mod tests {
    use super::{has_action, island_names};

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
}
