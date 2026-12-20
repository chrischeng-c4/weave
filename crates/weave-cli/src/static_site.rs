//! `weave build --static`: runs the server binary, which writes the files, and
//! puts them at the output folder (ADR 0021).

use std::collections::BTreeSet;
use std::env;
use std::ffi::{OsStr, OsString};
use std::fs::{self, DirEntry, File, FileType};
use std::io::{ErrorKind, Read as _};
use std::path::{Component, Path, PathBuf};
use std::process::{Child, Command, ExitStatus};
use std::thread::sleep;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};

use crate::package::lock;
use crate::project::Project;

/// The file that marks an output of this command.
const MARK: &str = ".weave-static";
/// The file that marks a staging folder. Its owner holds a lock on it.
const STAGING_MARK: &str = ".weave-staging";
/// The file that the export writes last.
const LAST: &str = ".nojekyll";
/// How long the binary has to start the export.
const START: Duration = Duration::from_secs(60);
const START_VARIABLE: &str = "WEAVE_STATIC_START_SECS";
/// How long the binary has to end after the export.
const END: Duration = Duration::from_secs(30);
const END_VARIABLE: &str = "WEAVE_STATIC_END_SECS";
/// The largest mark that is read.
const MARK_LIMIT: u64 = 16 * 1024 * 1024;
/// The file of the Finder of macOS. It is not a file of the user.
const FINDER: &str = ".DS_Store";

/// The folder of the static files that the app gets.
fn public_dir(project: &Project) -> PathBuf {
    env::var_os("WEAVE_PUBLIC_DIR").map_or_else(|| project.public_dir(), PathBuf::from)
}

/// `path` with the links of the folders that exist followed.
fn resolve(path: &Path) -> Result<PathBuf> {
    if let Ok(resolved) = path.canonicalize() {
        return Ok(resolved);
    }
    match (path.parent(), path.components().next_back()) {
        (Some(parent), Some(Component::Normal(name))) => Ok(resolve(parent)?.join(name)),
        _ => bail!("--out {} is not a path to a folder", path.display()),
    }
}

/// Whether two paths are one folder, also with other upper and lower case on a
/// file system that does not see it.
fn same(one: &Path, other: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        if let (Ok(one), Ok(other)) = (fs::metadata(one), fs::metadata(other)) {
            return one.dev() == other.dev() && one.ino() == other.ino();
        }
    }
    one == other
}

/// Whether `inner` is `outer` or is in it.
fn holds(outer: &Path, inner: &Path) -> bool {
    inner.ancestors().any(|folder| same(outer, folder))
}

/// The files that the mark of `out` lists. `None` without a mark.
fn read_mark(out: &Path) -> Result<Option<BTreeSet<String>>> {
    let path = out.join(MARK);
    if !fs::symlink_metadata(&path).is_ok_and(|mark| mark.is_file()) {
        return Ok(None);
    }
    let cannot = || {
        format!(
            "cannot read {}, so weave does not replace the folder",
            path.display()
        )
    };
    let mut text = Vec::new();
    File::open(&path)
        .and_then(|file| file.take(MARK_LIMIT + 1).read_to_end(&mut text))
        .with_context(cannot)?;
    if text.len() as u64 > MARK_LIMIT {
        return Err(anyhow!("it is too large")).with_context(cannot);
    }
    let mark: Value = serde_json::from_slice(&text).with_context(cannot)?;
    let files = mark["files"]
        .as_array()
        .filter(|_| mark["version"] == 1)
        .and_then(|files| {
            files
                .iter()
                .map(|file| file.as_str().map(str::to_owned))
                .collect::<Option<BTreeSet<_>>>()
        });
    match files {
        Some(files) => Ok(Some(files)),
        None => Err(anyhow!("it is not a list of files")).with_context(cannot),
    }
}

/// Each entry below `dir`, sorted, with its path from `dir` with `/`. It does
/// not follow links. `visit` says whether to look into a folder.
fn walk(
    dir: &Path,
    below: &str,
    visit: &mut impl FnMut(&str, FileType) -> Result<bool>,
) -> Result<()> {
    let cannot = || format!("cannot read {}", dir.display());
    let mut entries = fs::read_dir(dir)
        .and_then(Iterator::collect::<std::io::Result<Vec<_>>>)
        .with_context(cannot)?;
    entries.sort_by_key(DirEntry::file_name);
    for entry in entries {
        let kind = entry.file_type().with_context(cannot)?;
        let name = entry.file_name();
        if kind.is_file() && name == FINDER {
            continue;
        }
        // A name that is not UTF-8 is in no mark.
        let path = format!("{below}{}", name.to_string_lossy());
        if visit(&path, kind)? && kind.is_dir() {
            walk(&entry.path(), &format!("{path}/"), visit)?;
        }
    }
    Ok(())
}

/// An output folder can be replaced when it is not there, is empty, or holds
/// nothing else than the files that its mark lists. A listed file can be
/// changed or missing.
fn replaceable(out: &Path) -> Result<()> {
    let show = out.display();
    let metadata = match fs::symlink_metadata(out) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
        found => found.with_context(|| format!("cannot read {show}"))?,
    };
    if metadata.is_symlink() {
        bail!("--out {show} is a symbolic link; give the folder itself");
    }
    if !metadata.is_dir() {
        bail!("--out {show} is not a folder");
    }
    let Some(listed) = read_mark(out)? else {
        return walk(out, "", &mut |_, _| {
            bail!("--out {show} is not empty and has no {MARK}, so weave did not write it")
        });
    };
    let folders: BTreeSet<&str> = listed
        .iter()
        .flat_map(|file| file.match_indices('/').map(|(at, _)| &file[..at]))
        .collect();
    walk(out, "", &mut |path, kind| {
        let what = if kind.is_symlink() {
            "the symbolic link"
        } else if kind.is_dir() {
            if folders.contains(path) {
                return Ok(true);
            }
            "the folder"
        } else if kind.is_file() && (path == MARK || listed.contains(path)) {
            return Ok(false);
        } else {
            "the file"
        };
        bail!(
            "--out {show} holds {what} `{}`, which weave did not write; move it away. \
             A file of the site belongs in `public/`",
            path.escape_debug()
        )
    })
}

/// Writes the mark of `site`: the files that are in it.
fn write_mark(site: &Path) -> Result<()> {
    let mut files = Vec::new();
    walk(site, "", &mut |path, kind| {
        if kind.is_file() {
            files.push(path.to_owned());
        }
        Ok(true)
    })?;
    files.sort();
    let mark = json!({ "version": 1, "files": files }).to_string();
    fs::write(site.join(MARK), mark).with_context(|| format!("cannot write {}", site.display()))
}

/// The folder for a new output beside `out`: the start of its name.
fn staging_prefix(name: &OsStr) -> OsString {
    let mut prefix = OsString::from(".");
    prefix.push(name);
    prefix.push(".weave-staging-");
    prefix
}

/// The output folder of a build, checked before anything runs.
pub(crate) fn output(project: &Project, out: Option<&Path>) -> Result<PathBuf> {
    let path = match out {
        Some(out) => env::current_dir()
            .context("cannot find the current folder")?
            .join(out),
        None => project
            .target_dir
            .join("weave")
            .join(&project.name)
            .join("site"),
    };
    // Without a `/` at the end, which would follow a symbolic link.
    let path: PathBuf = path.components().collect();
    replaceable_link(&path)?;
    let path = resolve(&path)?;
    let root = project.root();
    if path.parent().is_none() || holds(&path, root) {
        bail!(
            "--out {} is the project or holds it; the output replaces the whole folder",
            path.display()
        );
    }
    let public = public_dir(project);
    let public = public.canonicalize().unwrap_or(public);
    if holds(&public, &path) || (public.is_dir() && holds(&path, &public)) {
        bail!(
            "--out {} is in the folder of the static files or holds it",
            path.display()
        );
    }
    // A build that was stopped can hold the only copy of the old output.
    if let (Some(parent), Some(name)) = (path.parent(), path.file_name()) {
        remove_stopped(parent, &staging_prefix(name).to_string_lossy(), &path);
    }
    replaceable(&path)?;
    Ok(path)
}

fn replaceable_link(path: &Path) -> Result<()> {
    if fs::symlink_metadata(path).is_ok_and(|found| found.is_symlink()) {
        bail!(
            "--out {} is a symbolic link; give the folder itself",
            path.display()
        );
    }
    Ok(())
}

/// A folder beside the output, on the same file system, for the new files.
struct Staging {
    dir: PathBuf,
    _lock: File,
}

impl Staging {
    fn new(out: &Path) -> Result<Self> {
        let (Some(parent), Some(name)) = (out.parent(), out.file_name()) else {
            bail!("--out {} has no folder above it", out.display());
        };
        fs::create_dir_all(parent).with_context(|| format!("cannot make {}", parent.display()))?;
        let mut prefix = staging_prefix(name);
        remove_stopped(parent, &prefix.to_string_lossy(), out);
        prefix.push(std::process::id().to_string());
        let dir = parent.join(prefix);
        let cannot = || format!("cannot make {}", dir.display());
        fs::create_dir(&dir).with_context(cannot)?;
        let lock = File::create_new(dir.join(STAGING_MARK)).with_context(cannot)?;
        lock.lock().with_context(cannot)?;
        Ok(Self { dir, _lock: lock })
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

/// Removes the staging folders of builds that were stopped: only folders with
/// the mark of a staging folder, whose lock is free. An old output in one goes
/// back to `out` when that is missing. It is removed only when `out` has a mark,
/// so the only copy stays.
fn remove_stopped(parent: &Path, prefix: &str, out: &Path) {
    let Ok(entries) = fs::read_dir(parent) else {
        return;
    };
    for entry in entries.flatten() {
        let real = entry.file_type().is_ok_and(|kind| kind.is_dir());
        if !real || !entry.file_name().to_string_lossy().starts_with(prefix) {
            continue;
        }
        let mark = entry.path().join(STAGING_MARK);
        if fs::symlink_metadata(&mark).is_ok_and(|mark| mark.is_file())
            && let Ok(mark) = File::open(mark)
            && mark.try_lock().is_ok()
        {
            let old = entry.path().join("old");
            if fs::symlink_metadata(&old).is_ok_and(|old| old.is_dir()) {
                let missing = fs::symlink_metadata(out)
                    .is_err_and(|error| error.kind() == ErrorKind::NotFound);
                if missing {
                    if let Err(error) = fs::rename(&old, out) {
                        eprintln!(
                            "weave: the old output is in {}; cannot put it back: {error}",
                            old.display()
                        );
                        continue;
                    }
                    eprintln!("weave: put back the old output of a stopped build");
                } else if !read_mark(out).is_ok_and(|mark| mark.is_some()) {
                    eprintln!("weave: an old output is in {}", old.display());
                    continue;
                }
            }
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

fn limit(variable: &str, default: Duration) -> Result<Duration> {
    match env::var(variable) {
        Ok(value) => value
            .parse()
            .map(Duration::from_secs)
            .with_context(|| format!("{variable} is not a number of seconds")),
        Err(_) => Ok(default),
    }
}

/// Stops the server binary, which this command started.
fn stop(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

/// Waits for the server binary. It is stopped when it does not make `site` in
/// time, so it does not export, and when it does not end after the export.
fn wait(child: &mut Child, site: &Path, start: Duration, end: Duration) -> Result<ExitStatus> {
    let begin = Instant::now();
    let mut started = false;
    let mut done: Option<Instant> = None;
    loop {
        if let Some(status) = child.try_wait().context("cannot wait for the server")? {
            return Ok(status);
        }
        started = started || site.exists();
        if !started && begin.elapsed() >= start {
            stop(child);
            bail!(
                "the server did not start the export in {} seconds, so it was stopped. \
                 `main` must call `weave::serve`, or `App::export` with WEAVE_STATIC_DIR. \
                 {START_VARIABLE} gives `main` more time",
                start.as_secs()
            );
        }
        if done.is_none() && site.join(LAST).is_file() {
            done = Some(Instant::now());
        }
        if done.is_some_and(|done| done.elapsed() >= end) {
            stop(child);
            bail!(
                "the server did not end in {} seconds after the export, so it was stopped. \
                 `main` must return after `weave::serve` or `App::export`. \
                 {END_VARIABLE} gives it more time",
                end.as_secs()
            );
        }
        sleep(Duration::from_millis(20));
    }
}

/// Runs the server binary and replaces `out` with what it wrote.
pub(crate) fn export(project: &Project, out: &Path) -> Result<()> {
    let start = limit(START_VARIABLE, START)?;
    let end = limit(END_VARIABLE, END)?;
    // No other build changes the package while it is copied.
    let _lock = lock(&project.package_dir())?;
    let staging = Staging::new(out)?;
    let site = staging.dir.join("site");

    let binary = project.server_binary();
    let mut command = Command::new(&binary);
    command
        .env("WEAVE_STATIC_DIR", &site)
        .env("WEAVE_PKG_DIR", project.package_dir())
        .env("WEAVE_PUBLIC_DIR", public_dir(project))
        .env_remove("WEAVE_DEV_BUILD");
    let mut child = command
        .spawn()
        .with_context(|| format!("cannot run {}", binary.display()))?;
    let status = wait(&mut child, &site, start, end)?;
    if !status.success() {
        bail!("the export failed: the server stopped with {status}");
    }
    if !site.exists() {
        bail!(
            "the server stopped without an export. \
             `main` must call `weave::serve`, or `App::export` with WEAVE_STATIC_DIR, \
             and return its error"
        );
    }
    if !site.join(LAST).is_file() {
        bail!("the export failed: the files are not complete");
    }
    publish(staging, &site, out)
}

/// Gives `site` the name `out`, with renames.
fn publish(staging: Staging, site: &Path, out: &Path) -> Result<()> {
    let cannot = || format!("cannot write {}", out.display());
    write_mark(site)?;
    // Again: the folder can have changed during the build.
    replaceable(out)?;
    if !out.exists() {
        return fs::rename(site, out).with_context(cannot);
    }
    let old = staging.dir.join("old");
    fs::rename(out, &old).with_context(cannot)?;
    if let Err(error) = fs::rename(site, out) {
        if fs::rename(&old, out).is_err() {
            let kept = old.display().to_string();
            // Keep the old output: do not remove the staging folder.
            std::mem::forget(staging);
            return Err(error)
                .with_context(|| format!("{}; the old files are in {kept}", cannot()));
        }
        return Err(error).with_context(cannot);
    }
    Ok(())
}
