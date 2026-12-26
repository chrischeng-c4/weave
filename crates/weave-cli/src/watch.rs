//! `weave dev` with file watch: build again after a change, start the server
//! again, and let the browser load the page again.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use notify::{Event, RecursiveMode, Watcher};

use crate::bundle::{self, Mode};
use crate::cli::BuildArgs;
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
struct Server {
    project: Project,
    child: Option<Child>,
    build: u32,
}

impl Server {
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

    /// Reads `Cargo.toml` again, builds, then starts the new server. The new
    /// project becomes the project of the server only when the build works, so
    /// a restart of static files still uses the binary that runs. When the build
    /// fails, the server that runs stays, so the browser keeps the last page
    /// that worked.
    fn rebuild(&mut self) {
        let project = self.reload();
        let result = bundle::build(&project, Mode::Dev).and_then(|()| {
            self.project = project;
            self.start()
        });
        if let Err(error) = result {
            eprintln!("weave: {error:#}");
            eprintln!("weave: waiting for a change");
        }
    }

    /// Reads the `Cargo.toml` of the app again: a change of its library or of
    /// its binaries changes the build. When that fails, the project of the last
    /// reading is used, and the reason is printed.
    fn reload(&self) -> Project {
        let args = BuildArgs {
            manifest_path: self.project.manifest_path.clone(),
            release: self.project.release,
            locked: self.project.locked,
        };
        match Project::load(&args) {
            Ok(project) => project,
            Err(error) => {
                eprintln!("weave: cannot read Cargo.toml again, keeping the last one: {error:#}");
                self.project.clone()
            }
        }
    }

    /// Handle one batch or check the running child after a quiet period.
    fn on_changes(&mut self, paths: Option<&[PathBuf]>) {
        let Some(paths) = paths else {
            if let Some(status) = self.stopped() {
                eprintln!("weave: the server stopped with {status}; waiting for a change");
            }
            return;
        };
        match action(&self.project.public_dir(), paths) {
            Some(Action::Rebuild) => {
                eprintln!("weave: change found, building");
                self.rebuild();
            }
            Some(Action::Restart) => {
                eprintln!("weave: static file changed");
                if let Err(error) = self.start() {
                    eprintln!("weave: {error:#}");
                }
            }
            None => {}
        }
    }
}

impl Drop for Server {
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

fn watch_targets(watcher: &mut impl Watcher, paths: Vec<PathBuf>) -> Result<()> {
    for target in paths {
        watcher
            .watch(&target, RecursiveMode::Recursive)
            .with_context(|| format!("cannot watch {}", target.display()))?;
        eprintln!("weave: watching {}", target.display());
    }
    Ok(())
}

/// Builds and runs the app, and does it again after each change. It returns
/// only with an error.
pub(crate) fn run(project: &Project, extra: &[PathBuf]) -> Result<()> {
    let (sender, events) = mpsc::channel();
    let mut watcher = notify::recommended_watcher(sender).context("cannot start the file watch")?;
    watch_targets(&mut watcher, targets(project, extra)?)?;

    let mut server = Server {
        project: project.clone(),
        child: None,
        build: 0,
    };
    server.rebuild();
    loop {
        server.on_changes(changes(&events)?.as_deref());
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

    #[test]
    fn targets_includes_existing_app_entries_and_extra_paths() {
        let base = std::env::temp_dir().join(format!("weave-watch-targets-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("src")).unwrap();
        std::fs::create_dir_all(base.join("public")).unwrap();
        let extra_file = base.join("extra.txt");
        std::fs::write(&extra_file, "ok").unwrap();
        let manifest = base.join("Cargo.toml");
        std::fs::write(&manifest, "[package]\nname = \"demo\"\n").unwrap();

        let project = super::Project {
            manifest_path: manifest,
            name: "demo".into(),
            library: None,
            binary: None,
            workspace_root: Default::default(),
            target_dir: base.join("target"),
            release: false,
            locked: false,
        };
        let list = super::targets(&project, std::slice::from_ref(&extra_file)).unwrap();
        assert!(list.iter().any(|p| p.ends_with("src")));
        assert!(list.iter().any(|p| p.ends_with("public")));
        assert!(list.iter().any(|p| p.ends_with("Cargo.toml")));
        assert!(list.iter().any(|p| p.ends_with("extra.txt")));

        // The file existed during discovery but vanished before registration.
        let (sender, events) = super::mpsc::channel();
        let mut watcher = notify::recommended_watcher(sender).unwrap();
        std::fs::remove_file(&extra_file).unwrap();
        let removed = list
            .into_iter()
            .filter(|p| p.ends_with("extra.txt"))
            .collect();
        let error = super::watch_targets(&mut watcher, removed).unwrap_err();
        assert!(error.to_string().contains("extra.txt"), "{error}");
        drop(watcher);
        assert!(events.try_iter().next().is_none());

        let err = super::targets(&project, &[base.join("missing.txt")]).unwrap_err();
        assert!(err.to_string().contains("cannot watch"));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn changes_debounces_events_ignores_access_and_reports_disconnect() {
        use std::sync::mpsc;

        let (tx, rx) = mpsc::channel();
        // Timeout when quiet.
        assert_eq!(super::changes(&rx).unwrap(), None);

        // Access event is ignored, modify event is collected, notify error is logged.
        let mut access =
            notify::Event::new(notify::EventKind::Access(notify::event::AccessKind::Read));
        access.paths.push(PathBuf::from("/app/src/read.rs"));
        tx.send(Ok(access)).unwrap();
        tx.send(Err(notify::Error::generic("transient"))).unwrap();
        let mut modify = notify::Event::new(notify::EventKind::Modify(
            notify::event::ModifyKind::Data(notify::event::DataChange::Content),
        ));
        modify.paths.push(PathBuf::from("/app/src/lib.rs"));
        tx.send(Ok(modify)).unwrap();

        let batch = super::changes(&rx).unwrap().unwrap();
        assert_eq!(batch, vec![PathBuf::from("/app/src/lib.rs")]);

        drop(tx);
        let err = super::changes(&rx).unwrap_err();
        assert!(err.to_string().contains("file watch stopped"));
    }

    #[test]
    fn server_starts_detects_exit_and_stops_cleanly() {
        use std::os::unix::fs::PermissionsExt as _;

        let base = std::env::temp_dir().join(format!("weave-watch-srv-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let bin_dir = base.join("target/debug");
        std::fs::create_dir_all(&bin_dir).unwrap();
        let bin = bin_dir.join("demo");
        std::fs::write(&bin, "#!/bin/sh\nexit 0\n").unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();

        let project = super::Project {
            manifest_path: base.join("Cargo.toml"),
            name: "demo".into(),
            library: None,
            binary: None,
            workspace_root: Default::default(),
            target_dir: base.join("target"),
            release: false,
            locked: false,
        };
        let mut server = super::Server {
            project: project.clone(),
            child: None,
            build: 0,
        };
        server.start().unwrap();
        assert_eq!(server.build, 1);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        let mut exited = None;
        while std::time::Instant::now() < deadline {
            if let Some(status) = server.stopped() {
                exited = Some(status);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(exited.is_some(), "child script should have exited");

        // Restarting a long-lived child and dropping kills it cleanly.
        std::fs::write(&bin, "#!/bin/sh\nexec sleep 30\n").unwrap();
        server.start().unwrap();
        assert_eq!(server.build, 2);
        assert!(server.stopped().is_none());
        // There is no Cargo.toml. A failed rebuild must leave this server alive.
        let running = server.child.as_ref().unwrap().id();
        server.on_changes(Some(&[base.join("src/lib.rs")]));
        assert_eq!(server.child.as_ref().unwrap().id(), running);
        assert_eq!(server.build, 2);
        assert!(server.stopped().is_none());
        server.stop();
        assert!(server.child.is_none());

        std::fs::remove_file(&bin).unwrap();
        let error = server.start().unwrap_err();
        assert!(error.to_string().contains("cannot run"));
        assert!(server.child.is_none());
        server.on_changes(Some(&[base.join("public/changed.css")]));
        assert!(server.child.is_none());
        assert_eq!(server.build, 4);

        let _ = std::fs::remove_dir_all(&base);
    }

    #[cfg(unix)]
    #[test]
    fn watch_rebuilds_sources_but_restarts_static_files_without_cargo() {
        use std::fs;
        use std::os::unix::fs::PermissionsExt as _;
        use std::process::Command;

        // The mock Cargo command succeeds without replacing our tiny Wasm fixture.
        // Keep all environment overrides local to a single invocation.
        const CHILD: &str = "WEAVE_WATCH_TEST_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let dir =
                std::env::temp_dir().join(format!("weave-watch-rebuild-{}", std::process::id()));
            fs::create_dir(&dir).unwrap();
            let out = Command::new(std::env::current_exe().unwrap())
                .current_dir(&dir)
                .env(CHILD, "1")
                .env("CARGO", "true")
                .env("WEAVE_PUBLIC_DIR", "my public")
                .args([
                    "--exact",
                    "watch::tests::watch_rebuilds_sources_but_restarts_static_files_without_cargo",
                ])
                .output()
                .unwrap();
            fs::remove_dir_all(dir).unwrap();
            assert!(out.status.success(), "{out:?}");
            assert!(String::from_utf8_lossy(&out.stdout).contains("1 passed"));
            return;
        }
        let root = std::env::current_dir().unwrap();
        let project = super::Project {
            manifest_path: root.join("Cargo.toml"),
            name: "app".into(),
            library: None,
            binary: None,
            workspace_root: Default::default(),
            target_dir: root.join("target"),
            release: false,
            locked: false,
        };
        let wasm = project.wasm_file();
        fs::create_dir_all(wasm.parent().unwrap()).unwrap();
        fs::write(&wasm, b"\0asm\x01\0\0\0").unwrap();
        let bin = project.server_binary();
        fs::create_dir_all(bin.parent().unwrap()).unwrap();
        fs::write(
            &bin,
            r#"#!/bin/sh
test -f "$WEAVE_PKG_DIR/app.js" || exit 10
printf '%s|%s' "$WEAVE_DEV_BUILD" "$WEAVE_PUBLIC_DIR" > launch
"#,
        )
        .unwrap();
        fs::set_permissions(&bin, fs::Permissions::from_mode(0o700)).unwrap();
        // Drive real filesystem changes through notify without depending on the
        // OS debounce interval. Polling completes before each batch is consumed.
        fs::create_dir(root.join("src")).unwrap();
        fs::create_dir(root.join("public")).unwrap();
        let (sender, events) = super::mpsc::channel();
        let mut watcher =
            notify::PollWatcher::new(sender, notify::Config::default().with_manual_polling())
                .unwrap();
        super::watch_targets(&mut watcher, super::targets(&project, &[]).unwrap()).unwrap();
        let mut server = super::Server {
            project: project.clone(),
            child: None,
            build: 0,
        };
        server.on_changes(None);
        server.on_changes(Some(&[root.join("src/.editor")]));
        assert_eq!(server.build, 0);
        for (build, change, expected) in [
            (1, "src/lib.rs", Action::Rebuild),
            (2, "public/theme.css", Action::Restart),
        ] {
            let file = root.join(change);
            fs::write(&file, "changed").unwrap();
            watcher.poll_blocking().unwrap();
            let paths = super::changes(&events)
                .unwrap()
                .expect("a file notification");
            assert!(paths.contains(&file), "{paths:?}");
            assert_eq!(action(&project.public_dir(), &paths), Some(expected));
            server.on_changes(Some(&paths));
            let status = server.child.as_mut().unwrap().wait().unwrap();
            assert!(status.success());
            server.on_changes(None);
            assert!(server.child.is_none());
            assert_eq!(
                fs::read_to_string("launch").unwrap(),
                format!("{}-{build}|my public", std::process::id())
            );
            // The second launch can only succeed if it skips the Wasm build.
            fs::write(&wasm, b"invalid").unwrap();
        }
    }

    /// Writes the output of `cargo metadata` of the app in `dir`. Each target is
    /// a pair of a name and a kind, for example `("app", "cdylib")`.
    #[cfg(unix)]
    fn write_metadata(dir: &std::path::Path, targets: &[(&str, &str)]) {
        let targets: Vec<_> = targets
            .iter()
            .map(|(name, kind)| {
                serde_json::json!({ "name": name, "kind": [kind], "crate_types": [kind] })
            })
            .collect();
        let metadata = serde_json::json!({
            "target_directory": dir.join("target"),
            "workspace_root": dir,
            "packages": [{
                "name": "app",
                "manifest_path": dir.join("Cargo.toml"),
                "targets": targets,
            }],
        });
        std::fs::write(dir.join("metadata.json"), metadata.to_string()).unwrap();
    }

    /// `weave dev` reads `Cargo.toml` again at each rebuild (issue 243). When
    /// the library becomes a `cdylib`, the next rebuild builds and starts the
    /// server, without a restart of `weave dev`.
    #[cfg(unix)]
    #[test]
    fn a_change_of_cargo_toml_is_read_at_the_next_rebuild() {
        use std::fs;
        use std::os::unix::fs::PermissionsExt as _;
        use std::process::Command;

        // The mock Cargo command reads the metadata of this test. The test runs
        // in a child process, so its environment does not reach other tests.
        const CHILD: &str = "WEAVE_WATCH_LIB_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let dir = std::env::temp_dir().join(format!("weave-watch-lib-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir(&dir).unwrap();
            let dir = dir.canonicalize().unwrap();
            fs::write(dir.join("Cargo.toml"), "[package]\nname = \"app\"\n").unwrap();
            let cargo = dir.join("cargo");
            fs::write(
                &cargo,
                format!(
                    "#!/bin/sh\ncase \"$1\" in\n    metadata) cat '{d}/metadata.json' ;;\n    build|rustc) ;;\n    *) exit 64 ;;\nesac\n",
                    d = dir.display()
                ),
            )
            .unwrap();
            fs::set_permissions(&cargo, fs::Permissions::from_mode(0o755)).unwrap();
            write_metadata(&dir, &[("app", "rlib")]);
            let out = Command::new(std::env::current_exe().unwrap())
                .current_dir(&dir)
                .env(CHILD, "1")
                .env("CARGO", &cargo)
                .args([
                    "--exact",
                    "watch::tests::a_change_of_cargo_toml_is_read_at_the_next_rebuild",
                ])
                .output()
                .unwrap();
            let _ = fs::remove_dir_all(&dir);
            assert!(out.status.success(), "{out:?}");
            assert!(String::from_utf8_lossy(&out.stdout).contains("1 passed"));
            return;
        }
        let root = std::env::current_dir().unwrap();
        let args = crate::cli::BuildArgs {
            manifest_path: root.join("Cargo.toml"),
            release: false,
            locked: false,
        };
        // The library is an rlib when `weave dev` starts. Cargo writes no
        // WebAssembly file for it, so the rebuild stops before Cargo.
        let project = super::Project::load(&args).unwrap();
        let mut server = super::Server {
            project: project.clone(),
            child: None,
            build: 0,
        };
        let manifest_change = [root.join("Cargo.toml")];
        server.on_changes(Some(&manifest_change));
        assert_eq!(server.build, 0);
        assert!(server.child.is_none());

        // The developer makes the library a cdylib. The next rebuild must read
        // the new `Cargo.toml`, not the copy from the start of `weave dev`.
        write_metadata(&root, &[("app", "cdylib")]);
        let wasm = project.wasm_file();
        fs::create_dir_all(wasm.parent().unwrap()).unwrap();
        fs::write(&wasm, b"\0asm\x01\0\0\0").unwrap();
        let bin = project.server_binary();
        fs::create_dir_all(bin.parent().unwrap()).unwrap();
        fs::write(&bin, "#!/bin/sh\nexec sleep 30\n").unwrap();
        fs::set_permissions(&bin, fs::Permissions::from_mode(0o700)).unwrap();
        server.on_changes(Some(&manifest_change));
        assert_eq!(server.build, 1, "the rebuild must read the new Cargo.toml");
        assert!(server.child.is_some());
    }

    /// A build that fails after `Cargo.toml` changed must not change the binary
    /// of the server that runs. A restart for a static file starts the binary of
    /// the last build that worked (issue 243).
    #[cfg(unix)]
    #[test]
    fn a_failed_build_keeps_the_binary_of_the_server_that_runs() {
        use std::fs;
        use std::os::unix::fs::PermissionsExt as _;
        use std::process::Command;

        // The mock Cargo fails its build while the file `fail` exists.
        const CHILD: &str = "WEAVE_WATCH_FAIL_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let dir = std::env::temp_dir().join(format!("weave-watch-fail-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir(&dir).unwrap();
            let dir = dir.canonicalize().unwrap();
            fs::write(dir.join("Cargo.toml"), "[package]\nname = \"app\"\n").unwrap();
            let cargo = dir.join("cargo");
            fs::write(
                &cargo,
                format!(
                    "#!/bin/sh\ncase \"$1\" in\n    metadata) cat '{d}/metadata.json' ;;\n    build|rustc) test ! -f '{d}/fail' ;;\n    *) exit 64 ;;\nesac\n",
                    d = dir.display()
                ),
            )
            .unwrap();
            fs::set_permissions(&cargo, fs::Permissions::from_mode(0o755)).unwrap();
            write_metadata(&dir, &[("app", "cdylib")]);
            let out = Command::new(std::env::current_exe().unwrap())
                .current_dir(&dir)
                .env(CHILD, "1")
                .env("CARGO", &cargo)
                .args([
                    "--exact",
                    "watch::tests::a_failed_build_keeps_the_binary_of_the_server_that_runs",
                ])
                .output()
                .unwrap();
            let _ = fs::remove_dir_all(&dir);
            assert!(out.status.success(), "{out:?}");
            assert!(String::from_utf8_lossy(&out.stdout).contains("1 passed"));
            return;
        }
        let root = std::env::current_dir().unwrap();
        let args = crate::cli::BuildArgs {
            manifest_path: root.join("Cargo.toml"),
            release: false,
            locked: false,
        };
        let project = super::Project::load(&args).unwrap();
        let wasm = project.wasm_file();
        fs::create_dir_all(wasm.parent().unwrap()).unwrap();
        fs::write(&wasm, b"\0asm\x01\0\0\0").unwrap();
        let bin = project.server_binary();
        fs::create_dir_all(bin.parent().unwrap()).unwrap();
        fs::write(&bin, "#!/bin/sh\nexec sleep 30\n").unwrap();
        fs::set_permissions(&bin, fs::Permissions::from_mode(0o700)).unwrap();
        let mut server = super::Server {
            project: project.clone(),
            child: None,
            build: 0,
        };
        let manifest_change = [root.join("Cargo.toml")];
        let style = [root.join("public/style.css")];
        server.on_changes(Some(&manifest_change));
        assert_eq!(server.build, 1);

        // The next build fails. The new `Cargo.toml` names another binary, so
        // the project read at this rebuild would point at a file that does not exist.
        write_metadata(&root, &[("app", "cdylib"), ("app-two", "bin")]);
        fs::write(root.join("fail"), "").unwrap();
        server.on_changes(Some(&manifest_change));
        assert_eq!(server.build, 1);
        assert!(server.child.is_some());

        // A static file changes. The server that runs must start again.
        server.on_changes(Some(&style));
        assert_eq!(server.build, 2);
        assert!(
            server.child.is_some(),
            "the restart must start the binary of the last build that worked"
        );
    }
}
