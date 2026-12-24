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

use crate::slots::Slot;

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
    _slot: Option<Slot>,
}

impl Process {
    /// Starts the browser. It returns the address that the browser prints
    /// after `before`.
    pub(crate) async fn start(
        mut command: Command,
        program: &Path,
        profile: PathBuf,
        before: &'static str,
        slot: Slot,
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
        let browser = Self {
            process,
            profile,
            _slot: Some(slot),
        };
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
            _slot: None,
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

#[cfg(all(test, unix))]
mod tests {
    use std::io::{BufRead as _, BufReader};
    use std::os::unix::process::CommandExt as _;
    use std::time::Instant;

    use super::*;
    use crate::slots::tests::another_test;

    const END: &str = "WEAVE_TEST_END";
    const PLACES: &str = "WEAVE_TEST_PLACES";
    const SOON: Duration = Duration::from_secs(10);

    /// A browser that is a shell with a child process, as a browser has.
    fn fake(script: &str) -> Command {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", script]);
        command
    }

    const RUNS: &str = "sleep 30 & echo 'at here' >&2; wait";

    async fn start(places: &Path, script: &str) -> Process {
        let slot = Slot::acquire(places, 1).await;
        let shell = Path::new("/bin/sh");
        Process::start(fake(script), shell, new_profile(), "at ", slot)
            .await
            .0
    }

    /// The pids of a process group.
    fn group_of(group: u32) -> Vec<u32> {
        let output = Command::new("ps")
            .args(["-A", "-o", "pid=,pgid="])
            .output()
            .expect("the list of processes");
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .filter_map(|line| {
                let mut words = line.split_whitespace().map(str::parse::<u32>);
                let (pid, of) = (words.next()?.ok()?, words.next()?.ok()?);
                (of == group).then_some(pid)
            })
            .collect()
    }

    fn group_id(pid: u32) -> u32 {
        let output = Command::new("ps")
            .args(["-o", "pgid=", "-p", &pid.to_string()])
            .output()
            .expect("the group of a process");
        String::from_utf8_lossy(&output.stdout)
            .trim()
            .parse()
            .expect("the browser runs")
    }

    /// Not a test by itself: the program of the tests that end one.
    #[tokio::test]
    async fn a_program_with_a_browser() {
        let Ok(end) = std::env::var(END) else {
            return;
        };
        let places = PathBuf::from(std::env::var_os(PLACES).expect("the places"));
        let browser = start(&places, RUNS).await;
        println!(
            "\nbrowser {} {}",
            browser.process.id(),
            browser.profile.display()
        );
        // The parent reads the line, then it says when to go on.
        let mut go = String::new();
        std::io::stdin().read_line(&mut go).expect("the parent");
        match end.as_str() {
            "panic" => panic!("the test fails"),
            "exit" => std::process::exit(0),
            "abort" => std::process::abort(),
            _ => std::thread::sleep(Duration::from_secs(60)),
        }
    }

    /// Starts a program with a browser, ends it, and looks for what is left.
    fn leaves_nothing(end: &str, signal: Option<(&str, bool)>) {
        let places = new_profile();
        let mut program = Command::new(std::env::current_exe().expect("the test program"))
            .args([
                "process::tests::a_program_with_a_browser",
                "--exact",
                "--nocapture",
            ])
            .env(END, end)
            .env(PLACES, &places)
            // A group of its own, as a shell gives a command.
            .process_group(0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("the test program");
        let lines = BufReader::new(program.stdout.take().expect("a pipe")).lines();
        let line = lines
            .map_while(Result::ok)
            .find_map(|line| line.strip_prefix("browser ").map(str::to_owned))
            .expect("the program has a browser");
        let (pid, profile) = line.split_once(' ').expect("a pid and a profile");
        let group = group_id(pid.parse().expect("a pid"));
        let profile = PathBuf::from(profile);
        assert!(group_of(group).len() >= 2, "the browser and its child");
        assert!(profile.exists());

        if let Some((name, whole_group)) = signal {
            let target = if whole_group {
                format!("-{}", program.id())
            } else {
                program.id().to_string()
            };
            let sent = Command::new("kill")
                .args(["-s", name, "--", &target])
                .status()
                .expect("the program `kill`");
            assert!(sent.success(), "kill -s {name}");
        } else {
            drop(program.stdin.take());
        }
        program.wait().expect("the program ends");

        // The place is free only when the browser is gone.
        let (free, _done) = another_test(&places, 1);
        let got = free.recv_timeout(SOON);
        let left_profile = profile.exists();
        let end_of_wait = Instant::now() + SOON;
        while !group_of(group).is_empty() && Instant::now() < end_of_wait {
            std::thread::sleep(Duration::from_millis(20));
        }
        let left = group_of(group);
        for pid in &left {
            // Only processes of the fake browser of this test.
            let _ = Command::new("kill")
                .args(["-s", "KILL", &pid.to_string()])
                .status();
        }
        let _ = std::fs::remove_dir_all(&places);
        let _ = std::fs::remove_dir_all(&profile);
        assert_eq!(left, Vec::<u32>::new(), "{end}: processes");
        assert!(got.is_ok(), "{end}: the place");
        assert!(!left_profile, "{end}: the profile when the place is free");
    }

    #[test]
    fn a_panic_leaves_nothing() {
        leaves_nothing("panic", None);
    }

    #[test]
    fn an_exit_leaves_nothing() {
        leaves_nothing("exit", None);
    }

    #[test]
    fn an_abort_leaves_nothing() {
        leaves_nothing("abort", None);
    }

    #[test]
    fn ctrl_c_leaves_nothing() {
        leaves_nothing("sleep", Some(("INT", true)));
    }

    #[test]
    fn the_timeout_of_a_shell_leaves_nothing() {
        leaves_nothing("sleep", Some(("TERM", false)));
    }

    #[test]
    fn kill_9_leaves_nothing() {
        leaves_nothing("sleep", Some(("KILL", false)));
    }

    /// The guard can be killed, for example when the memory runs out.
    #[tokio::test]
    async fn drop_stops_a_browser_whose_guard_is_gone() {
        let places = new_profile();
        let browser = start(&places, RUNS).await;
        let group = group_id(browser.process.id());
        let profile = browser.profile.clone();
        if group != browser.process.id() {
            let killed = Command::new("kill")
                .args(["-s", "KILL", &group.to_string()])
                .status()
                .expect("the program `kill`");
            assert!(killed.success(), "the guard of this browser");
        }

        drop(browser);

        let end = Instant::now() + SOON;
        while !group_of(group).is_empty() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(group_of(group), Vec::<u32>::new());
        assert!(!profile.exists());
        let _ = std::fs::remove_dir_all(places);
    }

    #[tokio::test]
    async fn no_browser_starts_without_a_place() {
        let places = new_profile();
        let (taken, done) = another_test(&places, 1);
        taken.recv_timeout(SOON).expect("the only place");
        let started = places.join("started");
        let script = format!("touch '{}'; {RUNS}", started.display());

        let start = start(&places, &script);
        tokio::pin!(start);
        let early = tokio::time::timeout(Duration::from_millis(300), &mut start).await;
        assert!(early.is_err() && !started.exists(), "it waits");

        drop(done);
        let browser = tokio::time::timeout(SOON, start)
            .await
            .expect("the place is free");
        assert!(started.exists());
        drop(browser);
        let _ = std::fs::remove_dir_all(places);
    }
}
