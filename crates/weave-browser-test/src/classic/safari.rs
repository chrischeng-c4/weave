//! The safaridriver process. Safari opens a window, so it starts only in CI
//! (ADR 0029).

use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::io::{BufRead as _, BufReader, Read, Write as _};
use std::net::TcpListener;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Arc, LazyLock, Mutex};
use std::thread::ThreadId;
use std::time::Duration;

use tokio::sync::OwnedMutexGuard;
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

/// Safari has one session at a time, so one test program at a time has it.
const PLACES: &str = "/tmp/weave-safari-slots";

/// The command line of the Safari of a session. Safari is not a child of
/// safaridriver and stays after it.
const AUTOMATION: &str = "MacOS/Safari .*--automation";

/// What safaridriver printed, for a failure.
pub(super) type Output = Arc<Mutex<String>>;

/// The safaridriver that the pages of a program share. It starts with the
/// first page and stays. A `static` is never dropped, so the guard stops it
/// when the program ends (ADR 0029, decision 24).
pub(super) struct Shared {
    /// One page at a time. Nothing in it belongs to a runtime: each test has
    /// its own.
    running: Arc<tokio::sync::Mutex<Option<Running>>>,
    /// The threads of the tests that have the driver or wait for it.
    claims: Claims,
    /// How long a page waits for the driver. All tests of a program can be
    /// before it in the queue, so it is long.
    wait: Duration,
    notes: Mutex<Vec<String>>,
}

impl Default for Shared {
    fn default() -> Self {
        Self {
            running: Arc::default(),
            claims: Claims::default(),
            wait: Duration::from_secs(10 * 60),
            notes: Mutex::default(),
        }
    }
}

type Claims = Arc<Mutex<HashSet<ThreadId>>>;

/// The thread of one page, from before its wait until it gives the driver up.
/// It also goes when the wait is given up.
struct Claim {
    claims: Claims,
    thread: ThreadId,
}

impl Claim {
    fn new(claims: &Claims) -> Self {
        let thread = std::thread::current().id();
        // It would wait for itself.
        let first = claims.lock().expect("not poisoned").insert(thread);
        assert!(first, "a test has one Safari page (ADR 0029)");
        Self {
            claims: Arc::clone(claims),
            thread,
        }
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        self.claims
            .lock()
            .expect("not poisoned")
            .remove(&self.thread);
    }
}

struct Running {
    process: Process,
    address: String,
    output: Output,
}

/// The one of this program.
static HERE: LazyLock<Arc<Shared>> = LazyLock::new(Arc::default);

/// The shared driver, for one page. Dropping it gives the driver to the next.
pub(super) struct Lease {
    shared: Arc<Shared>,
    running: OwnedMutexGuard<Option<Running>>,
    /// The session is being made. A lease that is dropped then leaves a driver
    /// that can have a session that nobody ends.
    starting: bool,
    _claim: Claim,
}

/// The lease of the driver of this program.
pub(super) async fn lease() -> Lease {
    HERE.lease(
        std::env::var_os(PROGRAM.variable),
        std::env::var_os("CI"),
        Path::new(PLACES),
        Some(AUTOMATION),
    )
    .await
}

impl Shared {
    /// Waits until no other page has the driver, and starts it when it does not
    /// run.
    pub(super) async fn lease(
        self: &Arc<Self>,
        named: Option<OsString>,
        ci: Option<OsString>,
        places: &Path,
        automation: Option<&str>,
    ) -> Lease {
        only_in_ci(ci.as_deref());
        let claim = Claim::new(&self.claims);
        let mut running = self.wait_for_the_driver().await;
        if let Some(old) = running.as_mut()
            && let Some(status) = old.process.ended()
        {
            self.say(&format!(
                "safaridriver ended ({status}), so a new safaridriver starts"
            ));
            *running = None;
        }
        if running.is_none() {
            let (process, address, output) = launch_with(named, ci, places, automation).await;
            *running = Some(Running {
                process,
                address,
                output,
            });
        }
        Lease {
            shared: Arc::clone(self),
            running,
            starting: true,
            _claim: claim,
        }
    }

    async fn wait_for_the_driver(&self) -> OwnedMutexGuard<Option<Running>> {
        let lock = Arc::clone(&self.running).lock_owned();
        // A test on another thread can be a part of the test that has the
        // driver. Then the wait would never end.
        tokio::time::timeout(self.wait, lock)
            .await
            .unwrap_or_else(|_| {
                let problem = format!(
                    "waited {:?} for the Safari page of another test. A test has one Safari \
                     page (ADR 0029)",
                    self.wait
                );
                self.say(&problem);
                panic!("{problem}");
            })
    }

    /// A line on standard error, also for a test that passes.
    fn say(&self, text: &str) {
        let _ = writeln!(std::io::stderr(), "weave-browser-test: {text}");
        self.notes
            .lock()
            .expect("not poisoned")
            .push(text.to_owned());
    }

    /// With another limit of the wait for the driver.
    #[cfg(test)]
    pub(super) fn with_wait(wait: Duration) -> Self {
        Self {
            wait,
            ..Self::default()
        }
    }

    /// How many pages have the driver or wait for it.
    #[cfg(test)]
    pub(super) fn claims(&self) -> usize {
        self.claims.lock().expect("not poisoned").len()
    }

    /// What it said on standard error.
    #[cfg(test)]
    pub(super) fn notes(&self) -> Vec<String> {
        self.notes.lock().expect("not poisoned").clone()
    }
}

impl Lease {
    /// The session is there.
    pub(super) fn started(&mut self) {
        self.starting = false;
    }

    /// The address and the output of the driver.
    pub(super) fn driver(&self) -> (String, Output) {
        let running = self.running.as_ref().expect("it runs");
        (running.address.clone(), Arc::clone(&running.output))
    }

    /// How the driver ended and what it printed, when it ended by itself.
    pub(super) fn ended(&mut self) -> Option<String> {
        let running = self.running.as_mut()?;
        let status = running.process.ended()?;
        let output = running.output.lock().expect("not poisoned");
        Some(format!(
            "safaridriver ended ({status}). Its output:\n{output}"
        ))
    }

    /// Stops a driver that can be busy or gone. The next page starts another.
    pub(super) fn stop(&mut self, why: &str) {
        let Some(mut running) = self.running.take() else {
            return;
        };
        let ended = running.process.ended();
        let ended = ended.map_or_else(String::new, |status| format!(" It had ended ({status})."));
        self.shared.say(&format!(
            "stopped safaridriver, because {why}.{ended} The next page starts a new safaridriver"
        ));
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        if self.starting {
            self.stop("a session did not start");
        }
    }
}

/// Nothing starts without the variable `CI`: Safari opens a window.
fn only_in_ci(ci: Option<&OsStr>) {
    assert!(
        ci.is_some_and(|ci| !["", "0", "false"].iter().any(|no| ci == *no)),
        "WEAVE_BROWSER=safari opens a window of Safari, so it runs only in CI: \
         the variable `CI` is not set (ADR 0029)"
    );
}

/// Starts safaridriver. It returns the address of the driver.
pub(super) async fn launch_with(
    named: Option<OsString>,
    ci: Option<OsString>,
    places: &Path,
    automation: Option<&str>,
) -> (Process, String, Output) {
    // Before all other work: nothing starts without it.
    only_in_ci(ci.as_deref());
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
