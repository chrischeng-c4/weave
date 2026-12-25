//! The Chromium process: where it is and how it starts.

use std::process::Command;

use crate::process::{Process, Program, new_profile};
use crate::slots::{self, Slot};

/// The variable that names the browser program.
const VARIABLE: &str = "WEAVE_CHROMIUM";

const PROGRAM: Program = Program {
    variable: VARIABLE,
    names: &[
        "chromium",
        "chromium-browser",
        "google-chrome",
        "google-chrome-stable",
    ],
    apps: &[
        "/Applications/Chromium.app/Contents/MacOS/Chromium",
        "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
    ],
    missing: "no Chromium found. Install Chromium or Google Chrome",
};

/// What Chromium prints before the address of its DevTools socket.
const BEFORE: &str = "DevTools listening on ";

/// Starts a headless Chromium with a new, empty profile. It returns the
/// address of its DevTools socket.
pub(super) async fn launch() -> (Process, String) {
    let program = PROGRAM
        .find_here()
        .unwrap_or_else(|problem| panic!("{problem}"));
    // Before the profile: a program that ends while it waits leaves nothing.
    let slot = Slot::acquire(&slots::folder(), slots::limit_here()).await;
    let profile = new_profile();
    let mut command = Command::new(&program);
    command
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
        ]);
    Process::start(command, &program, profile, BEFORE, slot).await
}

#[cfg(test)]
mod tests {
    use std::process::Command;
    use std::time::Duration;

    use super::{BEFORE, PROGRAM, VARIABLE, launch};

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
    // Only Chromium: it starts the browser through the launcher of the DevTools protocol.
    #[ignore = "needs Chromium"]
    async fn a_dropped_browser_leaves_no_process_and_no_profile() {
        let (browser, _address) = launch().await;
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
        assert_eq!(PROGRAM.find(Some(here.clone().into()), None, &[]), Ok(here));

        let problem = PROGRAM
            .find(Some("/no/such/browser".into()), None, &[])
            .unwrap_err();
        assert!(problem.contains(VARIABLE), "{problem}");
        assert!(problem.contains("/no/such/browser"), "{problem}");
    }

    #[test]
    fn without_a_browser_the_message_says_what_to_do() {
        let problem = PROGRAM
            .find(None, Some("/no/such/folder".into()), &[])
            .unwrap_err();
        assert!(problem.contains("no Chromium found"), "{problem}");
        assert!(problem.contains(VARIABLE), "{problem}");
    }

    #[test]
    fn a_known_application_is_found() {
        let here = std::env::current_exe().expect("the test program");
        let apps = [here.to_str().expect("a UTF-8 path")];
        assert_eq!(PROGRAM.find(None, None, &apps), Ok(here.clone()));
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
        let _ = crate::process::address(std::path::Path::new("fake-chrome"), stderr, BEFORE).await;
    }
}
