//! The Chromium process: where it is, how it starts and how it stops.

use std::ffi::OsString;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStderr, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tokio::sync::oneshot;

/// The variable that names the browser program.
const VARIABLE: &str = "WEAVE_CHROMIUM";

const NAMES: [&str; 4] = [
    "chromium",
    "chromium-browser",
    "google-chrome",
    "google-chrome-stable",
];

const MAC_APPS: [&str; 2] = [
    "/Applications/Chromium.app/Contents/MacOS/Chromium",
    "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
];

/// The program of `WEAVE_CHROMIUM` when it is set. If not, the first browser
/// in the folders of `PATH`, then the first of the known applications.
fn find(named: Option<OsString>, path: Option<OsString>, apps: &[&str]) -> Result<PathBuf, String> {
    if let Some(named) = named {
        let program = PathBuf::from(named);
        return if program.is_file() {
            Ok(program)
        } else {
            Err(format!(
                "{VARIABLE} is `{}`, and there is no such file",
                program.display()
            ))
        };
    }
    let folders: Vec<PathBuf> = path
        .map(|path| std::env::split_paths(&path).collect())
        .unwrap_or_default();
    NAMES
        .iter()
        .flat_map(|name| folders.iter().map(move |folder| folder.join(name)))
        .chain(apps.iter().map(PathBuf::from))
        .find(|program| program.is_file())
        .ok_or_else(|| {
            format!(
                "no Chromium found. Install Chromium or Google Chrome, or set {VARIABLE} \
                 to the program"
            )
        })
}

/// A running headless Chromium with a new, empty profile. Dropping it stops
/// the process and removes the profile.
pub(crate) struct Chromium {
    process: Child,
    profile: PathBuf,
}

impl Chromium {
    /// Starts the browser. It returns the address of its DevTools socket.
    pub(crate) async fn launch() -> (Self, String) {
        let program = find(
            std::env::var_os(VARIABLE),
            std::env::var_os("PATH"),
            &MAC_APPS,
        )
        .unwrap_or_else(|problem| panic!("{problem}"));
        let profile = new_profile();
        let mut command = Command::new(&program);
        // A group of its own, so that `drop` can stop the child processes too.
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        let mut process = command
            .arg("--headless=new")
            .arg("--remote-debugging-port=0")
            .arg(format!("--user-data-dir={}", profile.display()))
            // Nothing from the machine and nothing from the network: no
            // keychain, no first run, no update and no sync.
            .args([
                "--use-mock-keychain",
                "--password-store=basic",
                "--no-first-run",
                "--no-default-browser-check",
                "--disable-background-networking",
                "--disable-component-update",
                "--disable-extensions",
                "--disable-sync",
                "about:blank",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap_or_else(|error| {
                // No Chromium guard exists yet and no child has written to the profile.
                let _ = std::fs::remove_dir(&profile);
                panic!("cannot start {}: {error}", program.display());
            });
        let stderr = process.stderr.take().expect("stderr is a pipe");
        let browser = Self { process, profile };
        (browser, address(&program, stderr).await)
    }
}

/// Reads the address that Chromium prints, then keeps the pipe empty.
async fn address(program: &Path, stderr: ChildStderr) -> String {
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
            if let Some(address) = line.strip_prefix("DevTools listening on ") {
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
        Err(_) => "gave no DevTools address in 30 seconds",
    };
    panic!(
        "{} {problem}. Its output:\n{}",
        program.display(),
        output.lock().expect("not poisoned")
    );
}

fn new_profile() -> PathBuf {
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

impl Drop for Chromium {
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

#[cfg(test)]
mod tests {
    use std::process::Command;
    use std::time::Duration;

    use super::{Chromium, VARIABLE, find};

    /// The command lines of the processes that use this profile.
    fn users(profile: &str) -> Vec<String> {
        let output = Command::new("ps")
            .args(["-A", "-ww", "-o", "command="])
            .output()
            .expect("the list of processes");
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .filter(|line| line.contains(profile))
            .map(str::to_owned)
            .collect()
    }

    #[tokio::test]
    #[ignore = "needs Chromium"]
    async fn a_dropped_browser_leaves_no_process_and_no_profile() {
        let (browser, _address) = Chromium::launch().await;
        let profile = browser.profile.clone();
        let name = profile.to_str().expect("a UTF-8 path").to_owned();
        // The browser starts its child processes after it prints the address.
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert!(!users(&name).is_empty(), "the browser runs");

        drop(browser);

        // A killed process can stay in the list for a moment.
        let end = tokio::time::Instant::now() + Duration::from_secs(5);
        while !users(&name).is_empty() && tokio::time::Instant::now() < end {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert_eq!(users(&name), Vec::<String>::new());
        assert!(!profile.exists(), "the profile is removed");
    }

    #[test]
    fn the_variable_wins_and_must_name_a_file() {
        let here = std::env::current_exe().expect("the test program");
        assert_eq!(find(Some(here.clone().into()), None, &[]), Ok(here));

        let problem = find(Some("/no/such/browser".into()), None, &[]).unwrap_err();
        assert!(problem.contains(VARIABLE), "{problem}");
        assert!(problem.contains("/no/such/browser"), "{problem}");
    }

    #[test]
    fn without_a_browser_the_message_says_what_to_do() {
        let problem = find(None, Some("/no/such/folder".into()), &[]).unwrap_err();
        assert!(problem.contains("no Chromium found"), "{problem}");
        assert!(problem.contains(VARIABLE), "{problem}");
    }

    #[test]
    fn a_known_application_is_found() {
        let here = std::env::current_exe().expect("the test program");
        let apps = [here.to_str().expect("a UTF-8 path")];
        assert_eq!(find(None, None, &apps), Ok(here.clone()));
    }

    #[tokio::test]
    #[should_panic(expected = "stopped at start")]
    async fn address_panics_when_browser_exits_without_devtools_url() {
        let mut child = Command::new("/bin/sh")
            .args(["-c", "echo 'crash log' >&2; exit 1"])
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let stderr = child.stderr.take().unwrap();
        let _ = child.wait();
        let _ = super::address(std::path::Path::new("fake-chrome"), stderr).await;
    }
}
