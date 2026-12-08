//! Reads the route and island files of an app.

use std::fs;
use std::path::{Path, PathBuf};

use crate::route::{is_identifier, pattern, segment};

/// One page: a file below `src/routes`.
pub(crate) struct Page {
    pub(crate) module: String,
    pub(crate) file: PathBuf,
    pub(crate) pattern: String,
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
        folder.pages.push(Page {
            module,
            file,
            pattern,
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

#[cfg(test)]
mod tests {
    use super::island_names;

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
