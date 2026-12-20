//! The URL that `asset` and `PageRequest::asset` give (ADR 0022).

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};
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

/// A hash, and the size and the time of the file that it was made from.
struct Known {
    length: u64,
    modified: SystemTime,
    hash: String,
}

/// One asset that a page asked for, for the static export.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Use {
    /// The path as the app wrote it. There is no file.
    Missing(String),
    /// The file below `public/`, with `/` between its parts, and its hash.
    File(String, String),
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
            Some((relative, hash)) => {
                let url = format!("{}{suffix}", assets::hashed_name(file, &hash));
                self.record(Use::File(relative, hash));
                base_path::join(base, &url)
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
        let decoded = percent_decode_str(url.strip_prefix('/')?)
            .decode_utf8()
            .ok()?;
        let path = assets::public_path(&self.public_dir, &decoded)?;
        let metadata = std::fs::metadata(&path).ok()?;
        // Opening a pipe would block.
        if !metadata.is_file() {
            return None;
        }
        let relative: Vec<_> = Path::new(decoded.as_ref())
            .components()
            .map(|part| part.as_os_str().to_string_lossy())
            .collect();
        let relative = relative.join("/");
        // Without a time, a change cannot be seen: the hash is made each time.
        let modified = metadata.modified().ok();
        let length = metadata.len();
        if let Some(known) = lock(&self.hashes).get(&path)
            && known.length == length
            && Some(known.modified) == modified
        {
            return Some((relative, known.hash.clone()));
        }
        let hash = blocking(|| std::fs::read(&path).map(|bytes| assets::content_hash(&bytes)));
        let hash = hash.ok()?;
        if let Some(modified) = modified {
            let known = Known {
                length,
                modified,
                hash: hash.clone(),
            };
            lock(&self.hashes).insert(path, known);
        }
        Some((relative, hash))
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
