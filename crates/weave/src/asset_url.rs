//! The URL that `asset` and `PageRequest::asset` give (ADR 0022).

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs::Metadata;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::SystemTime;

use percent_encoding::percent_decode_str;
use tokio::runtime::{Handle, RuntimeFlavor};

use crate::{assets, base_path};

/// How many paths without a file are remembered, so that each is logged one
/// time. A path can come from data, so the list has an end.
const MISSING_LIMIT: usize = 1024;

/// The files of `public/` of one router and the hashes that are made.
pub(crate) struct Assets {
    public_dir: PathBuf,
    base_path: String,
    /// The development mode: the plain names.
    plain: bool,
    hashes: Mutex<HashMap<PathBuf, Known>>,
    missing: Mutex<HashSet<String>>,
}

/// A hash, and what the file was when it was made.
struct Known {
    stamp: Stamp,
    hash: String,
}

/// What shows that a file changed. Without it, a file is read again.
#[derive(PartialEq, Eq)]
struct Stamp {
    length: u64,
    modified: SystemTime,
    /// The inode and the change time. A file that is replaced or written gets
    /// another one, also when its size and its modification time stay.
    #[cfg(unix)]
    changed: (u64, i64, i64),
}

impl Stamp {
    /// `None` without a modification time: a change cannot be seen.
    fn of(metadata: &Metadata) -> Option<Self> {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt as _;
        Some(Self {
            length: metadata.len(),
            modified: metadata.modified().ok()?,
            #[cfg(unix)]
            changed: (metadata.ino(), metadata.ctime(), metadata.ctime_nsec()),
        })
    }
}

/// One asset that a page asked for, for the static export.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Use {
    /// The path as the app wrote it. There is no file.
    Missing(String),
    /// The name that the URL decodes to, the file below `public/`, both with
    /// `/` between their parts, and the hash of the file.
    File {
        name: String,
        file: String,
        hash: String,
    },
}

/// What the pages of one request asked for. The export puts it into the
/// extensions of its request.
#[derive(Clone, Default)]
pub(crate) struct Log(Arc<Mutex<BTreeSet<Use>>>);

impl Log {
    pub(crate) fn take(&self) -> BTreeSet<Use> {
        std::mem::take(&mut lock(&self.0))
    }
}

/// The assets as one request sees them.
#[derive(Clone)]
pub(crate) struct Scope {
    assets: Arc<Assets>,
    log: Option<Log>,
}

thread_local! {
    /// The scope of the view that is rendered now.
    static RENDERING: RefCell<Option<Scope>> = const { RefCell::new(None) };
}

/// Puts the scope of before back, also after a panic.
struct Restore(Option<Scope>);

impl Drop for Restore {
    fn drop(&mut self) {
        RENDERING.with(|current| *current.borrow_mut() = self.0.take());
    }
}

/// The URL of `path` for the view that is rendered now. In an island it is the
/// plain name, because the browser must give the same.
pub(crate) fn in_render(path: &str) -> String {
    match RENDERING.with(|current| current.borrow().clone()) {
        None => path.to_owned(),
        Some(scope) if weave_view::in_island() => base_path::join(&scope.assets.base_path, path),
        Some(scope) => scope.url(path),
    }
}

impl Scope {
    pub(crate) fn new(assets: Arc<Assets>, log: Option<Log>) -> Self {
        Self { assets, log }
    }

    /// Runs the renderer `render`, which gives `asset` this scope.
    pub(crate) fn render<T>(&self, render: impl FnOnce() -> T) -> T {
        let before = RENDERING.with(|current| current.borrow_mut().replace(self.clone()));
        let _restore = Restore(before);
        render()
    }

    /// The URL of `path`, with the hash of the file when it has one.
    pub(crate) fn url(&self, path: &str) -> String {
        if !path.starts_with('/') || path.starts_with("//") {
            return path.to_owned();
        }
        let base = &self.assets.base_path;
        if self.assets.plain {
            return base_path::join(base, path);
        }
        let end = path.find(['?', '#']).unwrap_or(path.len());
        let (file, suffix) = path.split_at(end);
        match self.assets.hash_of(file) {
            Some((source, hash)) => {
                let hashed = assets::hashed_name(file, &hash);
                // The hash goes into the text of the URL, so the name that a
                // server or a host looks for is the decoded text.
                if let Some(name) = decoded(&hashed) {
                    self.record(Use::File {
                        name: joined(&name),
                        file: source,
                        hash,
                    });
                }
                base_path::join(base, &format!("{hashed}{suffix}"))
            }
            None => {
                self.assets.report(path);
                self.record(Use::Missing(path.to_owned()));
                base_path::join(base, path)
            }
        }
    }

    fn record(&self, used: Use) {
        if let Some(log) = &self.log {
            lock(&log.0).insert(used);
        }
    }
}

impl Assets {
    pub(crate) fn new(public_dir: PathBuf, base_path: String, plain: bool) -> Self {
        Self {
            public_dir,
            base_path,
            plain,
            hashes: Mutex::default(),
            missing: Mutex::default(),
        }
    }

    /// The file of the URL path `url`, below `public/`, and the hash of its
    /// content. `None` when the server sends no such file, or cannot read it.
    fn hash_of(&self, url: &str) -> Option<(String, String)> {
        // A `/` at the end stays for this: it is not the name of a file.
        let file = decoded(url)?;
        let path = assets::public_path(&self.public_dir, &file)?;
        let source = joined(&file);
        let metadata = std::fs::metadata(&path).ok()?;
        // Opening a pipe would block.
        if !metadata.is_file() {
            return None;
        }
        let stamp = Stamp::of(&metadata);
        if let Some(known) = lock(&self.hashes).get(&path)
            && Some(&known.stamp) == stamp.as_ref()
        {
            return Some((source, known.hash.clone()));
        }
        let hash = blocking(|| std::fs::read(&path).map(|bytes| assets::content_hash(&bytes)));
        let hash = hash.ok()?;
        if let Some(stamp) = stamp {
            let known = Known {
                stamp,
                hash: hash.clone(),
            };
            lock(&self.hashes).insert(path, known);
        }
        Some((source, hash))
    }

    /// Says one time for each path that it has no file.
    fn report(&self, path: &str) {
        let mut missing = lock(&self.missing);
        if missing.len() < MISSING_LIMIT && missing.insert(path.to_owned()) {
            eprintln!(
                "weave: asset {}: it is not a file of the public folder, or it cannot be read; \
                 the page has the plain name",
                path.escape_debug()
            );
        }
    }
}

/// The decoded text of the URL path `url`, without the `/` at its start.
fn decoded(url: &str) -> Option<String> {
    let text = percent_decode_str(url.strip_prefix('/')?)
        .decode_utf8()
        .ok()?;
    Some(text.into_owned())
}

/// The parts of `path` with one `/` between them.
fn joined(path: &str) -> String {
    let parts: Vec<_> = Path::new(path)
        .components()
        .map(|part| part.as_os_str().to_string_lossy())
        .collect();
    parts.join("/")
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Runs `work`, which reads a file. On the multi-thread runtime, the other
/// tasks of this thread move away first.
fn blocking<T>(work: impl FnOnce() -> T) -> T {
    match Handle::try_current() {
        Ok(handle) if handle.runtime_flavor() == RuntimeFlavor::MultiThread => {
            tokio::task::block_in_place(work)
        }
        _ => work(),
    }
}
