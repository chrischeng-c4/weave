//! `weave build --static`: runs the server binary, which writes the files, and
//! puts them at the output folder (ADR 0021).

use std::env;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};
use std::process::{Child, Command, ExitStatus};
use std::thread::sleep;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};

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

/// An output folder can be replaced when it is not there, is empty or has the
/// mark of this command.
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
    let empty = fs::read_dir(out)
        .with_context(|| format!("cannot read {show}"))?
        .next()
        .is_none();
    let marked = fs::symlink_metadata(out.join(MARK)).is_ok_and(|mark| mark.is_file());
    if !empty && !marked {
        bail!("--out {show} is not empty and has no {MARK}, so weave did not write it");
    }
    Ok(())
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
        let mut prefix = OsString::from(".");
        prefix.push(name);
        prefix.push(".weave-staging-");
        remove_stopped(parent, &prefix.to_string_lossy());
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
/// the mark of a staging folder, whose lock is free.
fn remove_stopped(parent: &Path, prefix: &str) {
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
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

fn start_limit() -> Result<Duration> {
    match env::var(START_VARIABLE) {
        Ok(value) => value
            .parse()
            .map(Duration::from_secs)
            .with_context(|| format!("{START_VARIABLE} is not a number of seconds")),
        Err(_) => Ok(START),
    }
}

/// Waits for the server binary. When it does not make `site` in time, it does
/// not export: it is stopped.
fn wait(child: &mut Child, site: &Path, limit: Duration) -> Result<ExitStatus> {
    let start = Instant::now();
    let mut started = false;
    loop {
        if let Some(status) = child.try_wait().context("cannot wait for the server")? {
            return Ok(status);
        }
        started = started || site.exists();
        if !started && start.elapsed() >= limit {
            let _ = child.kill();
            let _ = child.wait();
            bail!(
                "the server did not start the export in {} seconds, so it was stopped. \
                 `main` must call `weave::serve`, or `App::export` with WEAVE_STATIC_DIR. \
                 {START_VARIABLE} gives `main` more time",
                limit.as_secs()
            );
        }
        sleep(Duration::from_millis(20));
    }
}

/// Runs the server binary and replaces `out` with what it wrote.
pub(crate) fn export(project: &Project, out: &Path) -> Result<()> {
    let limit = start_limit()?;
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
    let status = wait(&mut child, &site, limit)?;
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
    File::create(site.join(MARK)).with_context(cannot)?;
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
