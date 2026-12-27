//! The browser package of `weave build`: a folder whose name is the hash of its
//! content, and the manifest that names it (ADR 0017).

use std::fs::{self, File, TryLockError};
use std::io::{ErrorKind, Write as _};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};

const MANIFEST: &str = "weave-manifest.json";
/// The staging folders. Their names start with `.`, so the server sends none.
const STAGING: &str = ".staging-";
/// The file that a build locks while it writes into the package folder.
const LOCK: &str = ".weave-lock";
const HASH_LENGTH: usize = 16;

/// Makes the package folder and locks it, so that one build at a time writes
/// into it. It waits for another build. The lock ends when the file is
/// dropped, and the system ends it when the process ends.
pub(crate) fn lock(pkg: &Path) -> Result<File> {
    fs::create_dir_all(pkg).with_context(|| format!("cannot make {}", pkg.display()))?;
    let path = pkg.join(LOCK);
    let cannot_lock = || format!("cannot lock {}", path.display());
    let file = File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
        .with_context(cannot_lock)?;
    match file.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => {
            eprintln!("weave: waiting for another build of {}", pkg.display());
            file.lock().with_context(cannot_lock)?;
        }
        Err(TryLockError::Error(error)) => return Err(error).with_context(cannot_lock),
    }
    Ok(file)
}

/// Removes the manifest, so that the server uses the plain names. The folder
/// stays locked until the result is dropped.
pub(crate) fn remove_manifest(pkg: &Path) -> Result<File> {
    let lock = lock(pkg)?;
    let manifest = pkg.join(MANIFEST);
    match fs::remove_file(&manifest) {
        Err(error) if error.kind() != ErrorKind::NotFound => {
            Err(error).with_context(|| format!("cannot remove {}", manifest.display()))
        }
        _ => Ok(lock),
    }
}

/// The folder in which a package is made. It is removed when it is not published.
pub(crate) struct Staging {
    pkg: PathBuf,
    dir: PathBuf,
    /// Held until the package is published or the build fails.
    _lock: File,
}

impl Staging {
    /// An empty staging folder in the package folder `pkg`. Removes what a
    /// build that was stopped left.
    pub(crate) fn new(pkg: PathBuf) -> Result<Self> {
        let lock = lock(&pkg)?;
        let cannot_make = || format!("cannot make {}", pkg.display());
        for entry in fs::read_dir(&pkg).with_context(cannot_make)?.flatten() {
            if entry.file_name().to_string_lossy().starts_with(STAGING) {
                remove(&entry.path())?;
            }
        }
        let dir = pkg.join(format!("{STAGING}{}", std::process::id()));
        fs::create_dir(&dir).with_context(cannot_make)?;
        Ok(Self {
            pkg,
            dir,
            _lock: lock,
        })
    }

    pub(crate) fn dir(&self) -> &Path {
        &self.dir
    }

    /// Gives the staging folder the name of its hash and writes the manifest,
    /// last and with a rename. Then removes the packages that are not in use.
    /// Returns the hash folder, which holds the published package.
    pub(crate) fn publish(self, package: &str) -> Result<PathBuf> {
        let hash = hash(&self.dir)?;
        let (old, older) = read_manifest(&self.pkg);
        let previous = if old.as_deref() == Some(&hash) {
            older
        } else {
            old
        };

        let folder = self.pkg.join(&hash);
        // A folder with this name and another content is damaged.
        if !(folder.is_dir() && self::hash(&folder).is_ok_and(|found| found == hash)) {
            if folder.exists() {
                remove(&folder)?;
            }
            fs::rename(&self.dir, &folder)
                .with_context(|| format!("cannot make {}", folder.display()))?;
        }

        let mut manifest = json!({ "version": 1, "package": package, "hash": hash });
        if let Some(previous) = &previous {
            manifest["previous"] = json!(previous);
        }
        let temporary = self.pkg.join(format!(".{MANIFEST}.tmp"));
        let target = self.pkg.join(MANIFEST);
        fs::File::create(&temporary)
            .and_then(|mut file| {
                file.write_all(manifest.to_string().as_bytes())?;
                file.sync_all()
            })
            .and_then(|()| fs::rename(&temporary, &target))
            .with_context(|| format!("cannot write {}", target.display()))?;

        // The new package is in use from here on: a problem is not a failure.
        if let Err(error) = clean(&self.pkg, package, &[Some(&hash), previous.as_ref()]) {
            eprintln!("weave: cannot remove an old package: {error:#}");
        }
        Ok(folder)
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        // After `publish` there is nothing to remove.
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn is_hash(name: &str) -> bool {
    name.len() == HASH_LENGTH && name.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// `hash` and `previous` of the manifest, when they are hashes.
fn read_manifest(pkg: &Path) -> (Option<String>, Option<String>) {
    let manifest: Value = fs::read(pkg.join(MANIFEST))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    let field = |name: &str| {
        manifest[name]
            .as_str()
            .filter(|value| is_hash(value))
            .map(str::to_owned)
    };
    (field("hash"), field("previous"))
}

/// The files below `dir`, as paths from `root`.
pub(crate) fn files(root: &Path, dir: &Path, found: &mut Vec<(String, PathBuf)>) -> Result<()> {
    let context = || format!("cannot read {}", dir.display());
    for entry in fs::read_dir(dir).with_context(context)? {
        let path = entry.with_context(context)?.path();
        if path.is_dir() {
            files(root, &path, found)?;
        } else {
            let name: Vec<_> = path
                .strip_prefix(root)?
                .components()
                .map(|part| part.as_os_str().to_string_lossy())
                .collect();
            found.push((name.join("/"), path));
        }
    }
    Ok(())
}

/// The first hex digits of a SHA-256 over the path and the bytes of every file.
/// The lengths are part of it, so two sets of files cannot give the same input.
fn hash(dir: &Path) -> Result<String> {
    let mut found = Vec::new();
    files(dir, dir, &mut found)?;
    found.sort();
    let mut sha = Sha256::new();
    for (name, path) in found {
        let bytes = fs::read(&path).with_context(|| format!("cannot read {}", path.display()))?;
        sha.update((name.len() as u64).to_le_bytes());
        sha.update(name.as_bytes());
        sha.update((bytes.len() as u64).to_le_bytes());
        sha.update(&bytes);
    }
    Ok(sha.finalize()[..HASH_LENGTH / 2]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

fn remove(path: &Path) -> Result<()> {
    let removed = if path.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    };
    match removed {
        Err(error) if error.kind() != ErrorKind::NotFound => {
            Err(error).with_context(|| format!("cannot remove {}", path.display()))
        }
        _ => Ok(()),
    }
}

/// Removes the hash folders that are not in `keep`, and the plain files of
/// `weave dev` and of an older weave.
fn clean(pkg: &Path, package: &str, keep: &[Option<&String>]) -> Result<()> {
    for entry in fs::read_dir(pkg)?.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let kept = keep.iter().flatten().any(|hash| **hash == name);
        if is_hash(&name) && !kept && entry.path().is_dir() {
            remove(&entry.path())?;
        }
    }
    for name in [
        format!("{package}.js"),
        format!("{package}_bg.wasm"),
        "snippets".to_owned(),
    ] {
        remove(&pkg.join(name))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::hash;

    /// The same bytes under another path are another package.
    #[test]
    fn the_hash_has_the_paths_of_the_files() {
        let base = std::env::temp_dir().join(format!("weave-hash-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let of = |case: &str, file: &str| {
            let dir = base.join(case);
            fs::create_dir_all(dir.join("snippets")).unwrap();
            fs::write(dir.join(file), "same").unwrap();
            hash(&dir).unwrap()
        };
        assert_eq!(of("one", "a.js"), of("again", "a.js"));
        assert_ne!(of("one", "a.js"), of("name", "b.js"));
        assert_ne!(of("one", "a.js"), of("folder", "snippets/a.js"));
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn the_hash_includes_brotli_files() {
        let base = std::env::temp_dir().join(format!("weave-hash-br-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        fs::write(base.join("a.js"), "same").unwrap();
        let without = hash(&base).unwrap();
        fs::write(base.join("a.js.br"), "br-one").unwrap();
        let first = hash(&base).unwrap();
        fs::write(base.join("a.js.br"), "br-two").unwrap();
        let second = hash(&base).unwrap();
        assert_ne!(without, first);
        assert_ne!(first, second);
        fs::remove_dir_all(&base).unwrap();
    }
}
