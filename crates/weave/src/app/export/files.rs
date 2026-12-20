//! The files of an export: where they come from, and the output folder.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, ErrorKind, Write as _};
use std::path::{Path, PathBuf};

use super::path::NAME_LIMIT;
use crate::assets::is_public_name;

/// The empty file for GitHub Pages, which otherwise leaves out `_weave`. It is
/// written last, so it also says that the export is complete.
const LAST: &str = ".nojekyll";

/// What a file of the output holds.
pub(super) enum Content {
    Bytes(Vec<u8>),
    Copy(PathBuf),
}

/// Who wants to write a file.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Source {
    File,
    Page,
}

/// The names of the output, to find two sources for one file. Names that differ
/// only in upper and lower case are the same, as on some file systems.
#[derive(Default)]
pub(super) struct Tree(HashMap<String, Node>);

struct Node {
    /// The name as it was written.
    name: String,
    file: bool,
    label: String,
    source: Source,
}

impl Tree {
    pub(super) fn add(
        &mut self,
        parts: &[String],
        label: &str,
        source: Source,
        problems: &mut Vec<String>,
    ) {
        for end in 1..=parts.len() {
            let leaf = end == parts.len();
            if parts[end - 1].len() > NAME_LIMIT {
                problems.push(format!(
                    "{}: it cannot be a file: a name is longer than {NAME_LIMIT} bytes",
                    label.escape_debug()
                ));
                return;
            }
            let name = parts[..end].join("/");
            match self.0.get(&name.to_lowercase()) {
                Some(node) if node.name != name || node.file || leaf => {
                    // The message starts with the path of a page.
                    let (first, second) = match node.source {
                        Source::Page => (node.label.as_str(), label),
                        Source::File => (label, node.label.as_str()),
                    };
                    problems.push(format!(
                        "{}: two sources for one file, this and {}",
                        first.escape_debug(),
                        second.escape_debug()
                    ));
                    return;
                }
                Some(_) => {}
                None => {
                    self.0.insert(
                        name.to_lowercase(),
                        Node {
                            name,
                            file: leaf,
                            label: label.to_owned(),
                            source,
                        },
                    );
                }
            }
        }
    }
}

/// The files below `root` that the server sends, sorted, each with the parts of
/// its name. A folder that does not exist has none.
pub(super) fn walk(root: &Path, problems: &mut Vec<String>) -> Vec<(Vec<String>, PathBuf)> {
    fn visit(
        dir: &Path,
        parts: &mut Vec<String>,
        above: &mut Vec<PathBuf>,
        found: &mut Vec<(Vec<String>, PathBuf)>,
    ) -> io::Result<()> {
        // A symbolic link to a folder above it would repeat the files.
        let real = dir.canonicalize()?;
        if above.contains(&real) {
            return Err(io::Error::other("a symbolic link makes a circle"));
        }
        above.push(real);
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            // A name that is not UTF-8 is not in a URL.
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            if !is_public_name(&name) {
                continue;
            }
            let path = entry.path();
            // As the server does, it follows a symbolic link.
            let Ok(metadata) = fs::metadata(&path) else {
                continue;
            };
            parts.push(name);
            if metadata.is_dir() {
                visit(&path, parts, above, found)?;
            } else if metadata.is_file() {
                found.push((parts.clone(), path));
            }
            parts.pop();
        }
        above.pop();
        Ok(())
    }
    let mut found = Vec::new();
    if root.is_dir()
        && let Err(error) = visit(root, &mut Vec::new(), &mut Vec::new(), &mut found)
    {
        problems.push(format!("{}: cannot read it: {error}", root.display()));
    }
    found.sort();
    found
}

/// The output folder. It keeps what the export made, so that a failure can
/// remove that and nothing else.
pub(super) struct Folder {
    dir: PathBuf,
    /// The folders that the export made, the outer ones first.
    folders: Vec<PathBuf>,
    files: Vec<PathBuf>,
}

impl Folder {
    /// An empty folder at `dir`, which is not in the folder `public`.
    pub(super) fn new(dir: &Path, public: &Path) -> Result<Self, String> {
        let cannot = |error: io::Error| format!("cannot use the folder: {error}");
        let mut folder = Self {
            dir: dir.to_owned(),
            folders: Vec::new(),
            files: Vec::new(),
        };
        match fs::symlink_metadata(dir) {
            Err(error) if error.kind() == ErrorKind::NotFound => {
                folder.make(dir).map_err(cannot)?;
            }
            Err(error) => return Err(cannot(error)),
            Ok(metadata) if metadata.is_symlink() => {
                return Err("it is a symbolic link".to_owned());
            }
            Ok(metadata) if !metadata.is_dir() => return Err("it is not a folder".to_owned()),
            Ok(_) => {
                if fs::read_dir(dir).map_err(cannot)?.next().is_some() {
                    return Err("the folder is not empty".to_owned());
                }
            }
        }
        // The files of `public` would be copied into themselves.
        if let (Ok(dir), Ok(public)) = (dir.canonicalize(), public.canonicalize())
            && dir.starts_with(public)
        {
            folder.discard();
            return Err("it is in the folder of the static files (`public/`)".to_owned());
        }
        Ok(folder)
    }

    /// Makes `dir` and the folders above it that do not exist.
    fn make(&mut self, dir: &Path) -> io::Result<()> {
        if dir.as_os_str().is_empty() || dir.is_dir() {
            return Ok(());
        }
        if let Some(parent) = dir.parent() {
            self.make(parent)?;
        }
        fs::create_dir(dir)?;
        self.folders.push(dir.to_owned());
        Ok(())
    }

    /// Writes one new file. It does not replace a file: on some file systems
    /// two names are one.
    fn file(&mut self, parts: &[String], content: Content) -> io::Result<()> {
        let path = parts
            .iter()
            .fold(self.dir.clone(), |path, part| path.join(part));
        if let Some(parent) = path.parent() {
            self.make(parent)?;
        }
        let mut file = File::create_new(&path)?;
        self.files.push(path);
        match content {
            Content::Bytes(bytes) => file.write_all(&bytes),
            Content::Copy(source) => io::copy(&mut File::open(source)?, &mut file).map(drop),
        }
    }

    pub(super) fn write(mut self, files: Vec<(Vec<String>, Content)>) -> Result<(), String> {
        let last = (vec![LAST.to_owned()], Content::Bytes(Vec::new()));
        for (parts, content) in files.into_iter().chain([last]) {
            if let Err(error) = self.file(&parts, content) {
                self.discard();
                return Err(format!(
                    "{}: cannot write the file: {error}",
                    parts.join("/")
                ));
            }
        }
        Ok(())
    }

    /// Removes what the export made.
    pub(super) fn discard(&self) {
        for file in self.files.iter().rev() {
            let _ = fs::remove_file(file);
        }
        for folder in self.folders.iter().rev() {
            let _ = fs::remove_dir(folder);
        }
    }
}
