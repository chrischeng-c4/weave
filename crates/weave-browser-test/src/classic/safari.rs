//! The safaridriver process. Safari opens a window, so it starts only in CI
//! (ADR 0029).

use std::ffi::OsString;
use std::io::{BufRead as _, BufReader, Read};
use std::net::TcpListener;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::time::Instant;

use super::http;
use crate::process::{Process, Program, new_profile};
use crate::slots::Slot;

const PROGRAM: Program = Program {
    variable: "WEAVE_SAFARIDRIVER",
    names: &[],
    apps: &["/usr/bin/safaridriver"],
    missing: "no safaridriver found. It is a part of macOS",
};

/// Safari has one session at a time, so one test at a time has it.
const PLACES: &str = "/tmp/weave-safari-slots";

/// The command line of the Safari of a session. Safari is not a child of
/// safaridriver and stays after it.
const AUTOMATION: &str = "MacOS/Safari .*--automation";

/// What safaridriver printed, for a failure.
pub(super) type Output = Arc<Mutex<String>>;

/// Starts safaridriver. It returns the address of the driver.
pub(super) async fn launch() -> (Process, String, Output) {
    launch_with(
        std::env::var_os(PROGRAM.variable),
        std::env::var_os("CI"),
        Path::new(PLACES),
        Some(AUTOMATION),
    )
    .await
}

/// The safaridriver that the pages of a program share.
#[derive(Default)]
pub(super) struct Shared {
    notes: Mutex<Vec<String>>,
}

impl Shared {
    /// What it said on standard error.
    #[cfg(test)]
    pub(super) fn notes(&self) -> Vec<String> {
        self.notes.lock().expect("not poisoned").clone()
    }
}

pub(super) async fn launch_with(
    named: Option<OsString>,
    ci: Option<OsString>,
    places: &Path,
    automation: Option<&str>,
) -> (Process, String, Output) {
    // Before all other work: nothing starts without it.
    assert!(
        ci.is_some_and(|ci| !["", "0", "false"].iter().any(|no| ci == *no)),
        "WEAVE_BROWSER=safari opens a window of Safari, so it runs only in CI: \
         the variable `CI` is not set (ADR 0029)"
    );
    let program = PROGRAM
        .find(named, None, PROGRAM.apps)
        .unwrap_or_else(|problem| panic!("{problem}"));
    let slot = Slot::acquire(places, 1).await;
    // safaridriver cannot say which port it took, so the test takes one for it.
    let port = TcpListener::bind("127.0.0.1:0")
        .and_then(|listener| listener.local_addr())
        .expect("a free port")
        .port();
    let mut command = Command::new(&program);
    command
        .args(["--port", &port.to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::piped());
    let (process, stderr) = Process::spawn(command, &program, new_profile(), slot, automation);
    let mut process = process;
    let output = Output::default();
    drain(&output, stderr);
    drain(&output, process.take_stdout());
    let address = format!("127.0.0.1:{port}");
    let end = Instant::now() + Duration::from_secs(30);
    loop {
        let status = http::command(
            &address,
            "GET",
            "/status",
            &serde_json::Value::Null,
            Duration::from_secs(5),
        )
        .await;
        if status.is_ok() {
            return (process, address, output);
        }
        let problem = if let Some(status) = process.ended() {
            format!("stopped at start ({status})")
        } else if Instant::now() > end {
            "gave no answer in 30 seconds".to_owned()
        } else {
            tokio::time::sleep(Duration::from_millis(50)).await;
            continue;
        };
        // The last lines can still be in the pipe.
        tokio::time::sleep(Duration::from_millis(100)).await;
        panic!(
            "{} {problem}. Its output:\n{}",
            program.display(),
            output.lock().expect("not poisoned")
        );
    }
}

/// Reads a pipe of the driver, so that it does not fill up.
fn drain(output: &Output, pipe: impl Read + Send + 'static) {
    let seen = Arc::clone(output);
    std::thread::spawn(move || {
        for line in BufReader::new(pipe).lines().map_while(Result::ok) {
            let mut seen = seen.lock().expect("not poisoned");
            seen.push_str(&line);
            seen.push('\n');
        }
    });
}
