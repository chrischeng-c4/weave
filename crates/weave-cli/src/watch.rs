//! `weave dev` with file watch: build again after a change, start the server
//! again, and let the browser load the page again.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use notify::{Event, RecursiveMode, Watcher};

use crate::bundle;
use crate::project::Project;

/// Changes that come closer together than this are one change.
const QUIET: Duration = Duration::from_millis(200);

/// What a set of changed files needs.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Action {
    /// Only static files changed. The server reads them from the disk for
    /// each request, so there is nothing to build. The server starts again
    /// with a new build number, and the browser loads the page again.
    Restart,
    /// Source code changed. Build, then start the server again.
    Rebuild,
}

/// Editors write temporary files next to the file they save. They are not a
/// change of the app.
fn is_noise(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_none_or(|name| name.starts_with('.') || name.ends_with('~'))
}

/// Selects the action for the changed files. `public` is the folder of the
/// static files.
pub(crate) fn action(public: &Path, paths: &[PathBuf]) -> Option<Action> {
    let mut changed = paths.iter().filter(|path| !is_noise(path)).peekable();
    changed.peek()?;
    if changed.all(|path| path.starts_with(public)) {
        Some(Action::Restart)
    } else {
        Some(Action::Rebuild)
    }
}

/// The server process of the app. Each start has a new build number.
struct Server<'a> {
    project: &'a Project,
    child: Option<Child>,
    build: u32,
}

impl Server<'_> {
    fn stop(&mut self) {
        if let Some(mut child) = self.child.take() {
            // The process can be gone already. Then there is nothing to stop.
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    /// Stops the server that runs, then starts the server binary.
    fn start(&mut self) -> Result<()> {
        self.stop();
        self.build += 1;
        let binary = self.project.server_binary();
        let mut command = Command::new(&binary);
        command
            .env("WEAVE_PKG_DIR", self.project.package_dir())
            .env(
                "WEAVE_DEV_BUILD",
                format!("{}-{}", std::process::id(), self.build),
            );
        if std::env::var_os("WEAVE_PUBLIC_DIR").is_none() {
            command.env("WEAVE_PUBLIC_DIR", self.project.public_dir());
        }
        let child = command
            .spawn()
            .with_context(|| format!("cannot run {}", binary.display()))?;
        self.child = Some(child);
        Ok(())
    }

    /// The status of the server, when it stopped without a request from here.
    fn stopped(&mut self) -> Option<ExitStatus> {
        let status = self.child.as_mut()?.try_wait().ok()??;
        self.child = None;
        Some(status)
    }

    /// Builds, then starts the new server. When the build fails, the server
    /// that runs stays, so the browser keeps the last page that worked.
    fn rebuild(&mut self) {
        let result = bundle::build(self.project).and_then(|()| self.start());
        if let Err(error) = result {
            eprintln!("weave: {error:#}");
            eprintln!("weave: waiting for a change");
        }
    }
}

impl Drop for Server<'_> {
    fn drop(&mut self) {
        self.stop();
    }
}

/// The files of the app that `weave dev` watches, plus `extra`.
fn targets(project: &Project, extra: &[PathBuf]) -> Result<Vec<PathBuf>> {
    let root = project.root();
    let mut targets: Vec<PathBuf> = ["src", "public", "Cargo.toml", "build.rs"]
        .iter()
        .map(|name| root.join(name))
        .filter(|path| path.exists())
        .collect();
    for path in extra {
        let path = path
            .canonicalize()
            .with_context(|| format!("cannot watch {}", path.display()))?;
        targets.push(path);
    }
    Ok(targets)
}

/// Waits for the first change, then for the end of the group of changes.
/// Returns `None` when nothing changed in one period.
fn changes(events: &Receiver<notify::Result<Event>>) -> Result<Option<Vec<PathBuf>>> {
    let mut paths = Vec::new();
    let mut event = match events.recv_timeout(QUIET) {
        Ok(event) => event,
        Err(RecvTimeoutError::Timeout) => return Ok(None),
        Err(RecvTimeoutError::Disconnected) => bail!("the file watch stopped"),
    };
    loop {
        match event {
            Ok(event) if !event.kind.is_access() => paths.extend(event.paths),
            Ok(_) => {}
            Err(error) => eprintln!("weave: file watch: {error}"),
        }
        match events.recv_timeout(QUIET) {
            Ok(next) => event = next,
            Err(_) => return Ok(Some(paths)),
        }
    }
}

/// Builds and runs the app, and does it again after each change. It returns
/// only with an error.
pub(crate) fn run(project: &Project, extra: &[PathBuf]) -> Result<()> {
    let (sender, events) = mpsc::channel();
    let mut watcher = notify::recommended_watcher(sender).context("cannot start the file watch")?;
    for target in targets(project, extra)? {
        watcher
            .watch(&target, RecursiveMode::Recursive)
            .with_context(|| format!("cannot watch {}", target.display()))?;
        eprintln!("weave: watching {}", target.display());
    }

    let public = project.public_dir();
    let mut server = Server {
        project,
        child: None,
        build: 0,
    };
    server.rebuild();
    loop {
        let Some(paths) = changes(&events)? else {
            if let Some(status) = server.stopped() {
                eprintln!("weave: the server stopped with {status}; waiting for a change");
            }
            continue;
        };
        match action(&public, &paths) {
            Some(Action::Rebuild) => {
                eprintln!("weave: change found, building");
                server.rebuild();
            }
            Some(Action::Restart) => {
                eprintln!("weave: static file changed");
                if let Err(error) = server.start() {
                    eprintln!("weave: {error:#}");
                }
            }
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::{Action, action};

    fn paths(names: &[&str]) -> Vec<PathBuf> {
        names.iter().map(PathBuf::from).collect()
    }

    #[test]
    fn public_change_only_restarts() {
        let public = Path::new("/app/public");
        let changed = paths(&["/app/public/style.css", "/app/public/img/logo.svg"]);
        assert_eq!(action(public, &changed), Some(Action::Restart));
    }

    #[test]
    fn source_change_rebuilds() {
        let public = Path::new("/app/public");
        for name in [
            "/app/src/routes/index.rs",
            "/app/Cargo.toml",
            "/app/build.rs",
        ] {
            assert_eq!(action(public, &paths(&[name])), Some(Action::Rebuild));
        }
        // One source file in the group is enough for a build.
        let changed = paths(&["/app/public/style.css", "/app/src/lib.rs"]);
        assert_eq!(action(public, &changed), Some(Action::Rebuild));
        // A folder with a name that only starts like `public` is not the folder.
        let changed = paths(&["/app/public-notes/a.rs"]);
        assert_eq!(action(public, &changed), Some(Action::Rebuild));
    }

    #[test]
    fn editor_files_are_not_a_change() {
        let public = Path::new("/app/public");
        assert_eq!(action(public, &[]), None);
        let changed = paths(&["/app/src/routes/.index.rs.swp", "/app/src/lib.rs~"]);
        assert_eq!(action(public, &changed), None);
    }
}
