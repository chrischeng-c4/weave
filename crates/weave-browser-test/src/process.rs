//! The process of a browser: where the program is, how it starts and how it
//! stops.

use std::ffi::OsString;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStderr, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tokio::sync::oneshot;

/// Where the program of a browser can be.
pub(crate) struct Program {
    /// The variable that names the program.
    pub(crate) variable: &'static str,
    /// Its names in the folders of `PATH`.
    pub(crate) names: &'static [&'static str],
    /// The applications of macOS.
    pub(crate) apps: &'static [&'static str],
    /// What the failure says when there is no program.
    pub(crate) missing: &'static str,
}

impl Program {
    /// The program on this machine.
    pub(crate) fn find_here(&self) -> Result<PathBuf, String> {
        self.find(
            std::env::var_os(self.variable),
            std::env::var_os("PATH"),
            self.apps,
        )
    }

    /// The program of the variable when it is set. If not, the first name in
    /// the folders of `PATH`, then the first of the applications.
    pub(crate) fn find(
        &self,
        named: Option<OsString>,
        path: Option<OsString>,
        apps: &[&str],
    ) -> Result<PathBuf, String> {
        let variable = self.variable;
        if let Some(named) = named {
            let program = PathBuf::from(named);
            return if program.is_file() {
                Ok(program)
            } else {
                Err(format!(
                    "{variable} is `{}`, and there is no such file",
                    program.display()
                ))
            };
        }
        let folders: Vec<PathBuf> = path
            .map(|path| std::env::split_paths(&path).collect())
            .unwrap_or_default();
        self.names
            .iter()
            .flat_map(|name| folders.iter().map(move |folder| folder.join(name)))
            .chain(apps.iter().map(PathBuf::from))
            .find(|program| program.is_file())
            .ok_or_else(|| format!("{}, or set {variable} to the program", self.missing))
    }
}

/// A running browser with a new, empty profile. Dropping it stops the process
/// and removes the profile.
pub(crate) struct Process {
    process: Child,
    pub(crate) profile: PathBuf,
}

impl Process {
    /// Starts the browser. It returns the address that the browser prints
    /// after `before`.
    pub(crate) async fn start(
        mut command: Command,
        program: &Path,
        profile: PathBuf,
        before: &'static str,
    ) -> (Self, String) {
        // A group of its own, so that `drop` can stop the child processes too.
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        let mut process = command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap_or_else(|error| {
                // No guard exists yet, and no child has written to the profile.
                let _ = std::fs::remove_dir_all(&profile);
                panic!("cannot start {}: {error}", program.display());
            });
        let stderr = process.stderr.take().expect("stderr is a pipe");
        let browser = Self { process, profile };
        let address = address(program, stderr, before).await;
        (browser, address)
    }
}

/// Reads the address that the browser prints after `before`, then keeps the
/// pipe empty.
pub(crate) async fn address(program: &Path, stderr: ChildStderr, before: &'static str) -> String {
    let (sender, receiver) = oneshot::channel();
    // What the browser printed before the address, for a failure.
    let output = Arc::new(Mutex::new(String::new()));
    let seen = Arc::clone(&output);
    std::thread::spawn(move || {
        let mut sender = Some(sender);
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            if sender.is_none() {
                continue;
            }
            if let Some(address) = line.strip_prefix(before) {
                let _ = sender.take().map(|s| s.send(address.to_owned()));
            } else {
                let mut seen = seen.lock().expect("not poisoned");
                seen.push_str(&line);
                seen.push('\n');
            }
        }
    });
    let problem = match tokio::time::timeout(Duration::from_secs(30), receiver).await {
        Ok(Ok(address)) => return address,
        Ok(Err(_)) => "stopped at start",
        Err(_) => "gave no address in 30 seconds",
    };
    panic!(
        "{} {problem}. Its output:\n{}",
        program.display(),
        output.lock().expect("not poisoned")
    );
}

/// A new, empty folder for one browser.
pub(crate) fn new_profile() -> PathBuf {
    static NUMBER: AtomicU32 = AtomicU32::new(0);
    let time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("the clock is after 1970")
        .as_nanos();
    let profile = std::env::temp_dir().join(format!(
        "weave-browser-{}-{time}-{}",
        std::process::id(),
        NUMBER.fetch_add(1, Ordering::Relaxed)
    ));
    // `create_dir` fails when the folder exists, so the profile is new.
    std::fs::create_dir(&profile).expect("a new profile folder");
    profile
}

#[cfg(test)]
impl Process {
    /// A process that does nothing, for a driver without a browser.
    pub(crate) fn nothing() -> Self {
        let mut command = Command::new("sleep");
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        let process = command.arg("60").spawn().expect("the program `sleep`");
        Self {
            process,
            profile: new_profile(),
        }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        // Stopping only the first process leaves renderers of Google Chrome
        // behind on macOS. The program `kill` stops the whole group.
        #[cfg(unix)]
        let _ = Command::new("kill")
            .args(["-s", "KILL", "--", &format!("-{}", self.process.id())])
            .stderr(Stdio::null())
            .status();
        let _ = self.process.kill();
        let _ = self.process.wait();
        // The child processes of the browser can still write for a moment.
        for _ in 0..50 {
            if std::fs::remove_dir_all(&self.profile).is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Process {
    pub(crate) fn idle() -> Self {
        let mut command = Command::new("sleep");
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        Self { process: command.arg("600").spawn().expect("sleep"), profile: new_profile() }
    }
}
