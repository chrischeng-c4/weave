//! The client of classic WebDriver against a driver of its own. No browser is
//! needed, and no program of Safari starts.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::Router;
use axum::http::{Method, StatusCode, Uri};
use serde_json::{Value, json};

use super::{Classic, Limits, safari};
use crate::driver::Driver;
use crate::page::Page;

/// What a driver says to one command.
#[derive(Clone)]
enum Say {
    /// A value, with the status 200.
    Value(Value),
    /// An error of WebDriver.
    Error(&'static str, &'static str),
    /// A body that is no answer of WebDriver.
    Raw(u16, &'static str),
    /// Nothing, for ever.
    Silence,
}

/// The commands that the driver got: the method, the path and the body.
type Commands = Arc<Mutex<Vec<(String, String, Value)>>>;

type Script = dyn Fn(&str, &str, &Value) -> Option<Say> + Send + Sync;

/// A driver on a thread of its own, so that it answers also while the test
/// blocks, for example while a page is dropped. `script` says what it answers;
/// for `None` it gives the usual answer.
fn driver(
    script: impl Fn(&str, &str, &Value) -> Option<Say> + Send + Sync + 'static,
) -> (String, Commands) {
    let commands = Commands::default();
    let seen = Arc::clone(&commands);
    let script: Arc<Script> = Arc::new(script);
    let router = Router::new().fallback(move |method: Method, uri: Uri, body: String| {
        let seen = Arc::clone(&seen);
        let script = Arc::clone(&script);
        async move {
            let body: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
            let path = uri.path().to_owned();
            seen.lock()
                .unwrap()
                .push((method.to_string(), path.clone(), body.clone()));
            let say = script(method.as_str(), &path, &body).unwrap_or_else(|| {
                Say::Value(if method == Method::POST && path == "/session" {
                    json!({ "sessionId": "S", "capabilities": {} })
                } else {
                    Value::Null
                })
            });
            let (status, body) = match say {
                Say::Value(value) => (StatusCode::OK, json!({ "value": value }).to_string()),
                Say::Error(error, message) => (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    json!({ "value": { "error": error, "message": message } }).to_string(),
                ),
                Say::Raw(status, body) => (StatusCode::from_u16(status).unwrap(), body.to_owned()),
                Say::Silence => std::future::pending().await,
            };
            (status, body)
        }
    });
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    listener.set_nonblocking(true).unwrap();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async move {
            let listener = tokio::net::TcpListener::from_std(listener).unwrap();
            axum::serve(listener, router).await.unwrap();
        });
    });
    (address, commands)
}

const SHORT: Limits = Limits {
    session: Duration::from_millis(500),
    command: Duration::from_millis(500),
};

async fn client(
    script: impl Fn(&str, &str, &Value) -> Option<Say> + Send + Sync + 'static,
) -> (Classic, Commands) {
    let (address, commands) = driver(script);
    let classic = Classic::at(&address, SHORT).await.expect("a session");
    (classic, commands)
}

/// The commands as `METHOD path`.
fn lines(commands: &Commands) -> Vec<String> {
    commands
        .lock()
        .unwrap()
        .iter()
        .map(|(method, path, _)| format!("{method} {path}"))
        .collect()
}

fn body_of(commands: &Commands, line: &str) -> Value {
    commands
        .lock()
        .unwrap()
        .iter()
        .rev()
        .find(|(method, path, _)| format!("{method} {path}") == line)
        .unwrap_or_else(|| panic!("no command {line}"))
        .2
        .clone()
}

#[tokio::test]
async fn a_new_session_asks_for_safari_and_sets_the_script_limit() {
    let (_classic, commands) = client(|_, _, _| None).await;
    assert_eq!(
        lines(&commands),
        ["POST /session", "POST /session/S/timeouts"]
    );
    let asked = body_of(&commands, "POST /session");
    assert_eq!(
        asked["capabilities"]["alwaysMatch"],
        json!({ "browserName": "safari", "pageLoadStrategy": "normal" })
    );
    assert_eq!(
        body_of(&commands, "POST /session/S/timeouts"),
        json!({ "script": 1_000_000_007 })
    );
}

#[tokio::test]
async fn a_refused_session_names_the_error_and_the_message() {
    let (address, commands) = driver(|_, path, _| {
        (path == "/session").then_some(Say::Error("session not created", "already paired"))
    });
    let problem = Classic::at(&address, SHORT)
        .await
        .err()
        .expect("no session");
    for part in ["POST /session", "session not created", "already paired"] {
        assert!(problem.contains(part), "{part}: {problem}");
    }
    assert_eq!(lines(&commands), ["POST /session"]);
}

#[tokio::test]
async fn an_answer_without_a_session_id_is_a_failure() {
    let (address, _) = driver(|_, path, _| {
        (path == "/session").then_some(Say::Value(json!({ "capabilities": {} })))
    });
    let problem = Classic::at(&address, SHORT)
        .await
        .err()
        .expect("no session");
    assert!(problem.contains("sessionId"), "{problem}");
}

#[tokio::test]
async fn an_expression_is_the_body_of_a_script_and_not_given_to_eval() {
    let (classic, commands) = client(|_, path, _| {
        path.ends_with("/execute/sync")
            .then_some(Say::Value(json!([1, "a"])))
    })
    .await;
    assert_eq!(classic.eval("[1, 'a'] // why").await, Ok(json!([1, "a"])));
    let sent = body_of(&commands, "POST /session/S/execute/sync");
    assert_eq!(sent["script"], "return (\n[1, 'a'] // why\n);");
    assert_eq!(sent["args"], json!([]));
}

#[tokio::test]
async fn an_error_of_a_command_names_the_command_and_the_error() {
    let (classic, _) = client(|_, path, _| {
        path.ends_with("/execute/sync")
            .then_some(Say::Error("javascript error", "mine is wrong"))
    })
    .await;
    let problem = classic.eval("1").await.unwrap_err();
    for part in ["execute/sync", "javascript error", "mine is wrong"] {
        assert!(problem.contains(part), "{part}: {problem}");
    }
}

#[tokio::test]
async fn a_driver_that_gives_no_answer_is_a_failure() {
    let (classic, _) = client(|_, path, _| path.ends_with("/url").then_some(Say::Silence)).await;
    let start = Instant::now();
    let problem = classic.goto("http://a/").await.unwrap_err();
    assert!(problem.contains("no answer"), "{problem}");
    assert!(problem.contains("/url"), "{problem}");
    assert!(start.elapsed() < Duration::from_secs(5), "{problem}");
}

#[tokio::test]
async fn an_answer_that_is_no_answer_of_webdriver_is_a_failure() {
    for (status, body) in [(200, "not json"), (200, "{}"), (404, "")] {
        let (classic, _) = client(move |_, path, _| {
            path.ends_with("/execute/sync")
                .then_some(Say::Raw(status, body))
        })
        .await;
        let problem = classic.eval("1").await.unwrap_err();
        assert!(
            problem.contains("execute/sync"),
            "{status} {body:?}: {problem}"
        );
    }
}

#[tokio::test]
async fn goto_and_reload_are_commands_of_their_own() {
    let (classic, commands) = client(|_, _, _| None).await;
    classic.goto("http://a/b").await.unwrap();
    classic.reload().await.unwrap();
    assert_eq!(
        body_of(&commands, "POST /session/S/url"),
        json!({ "url": "http://a/b" })
    );
    assert_eq!(lines(&commands).last().unwrap(), "POST /session/S/refresh");
}

/// A script that Safari gets while it restores a page is lost, and its session
/// answers no more. So "back" is a command of its own, for which safaridriver
/// waits.
#[tokio::test]
async fn back_is_a_command_of_webdriver_and_no_script() {
    let (classic, commands) = client(|_, _, _| None).await;
    let page = page(classic);
    page.back().await;
    assert_eq!(lines(&commands)[2..], ["POST /session/S/back"]);
}

#[tokio::test]
async fn a_click_is_a_pointer_action_at_the_point() {
    let (classic, commands) = client(|_, _, _| None).await;
    classic.click(&json!([10.5, 20])).await.unwrap();
    assert_eq!(
        body_of(&commands, "POST /session/S/actions"),
        json!({ "actions": [{
            "type": "pointer", "id": "mouse", "parameters": { "pointerType": "mouse" },
            "actions": [
                { "type": "pointerMove", "duration": 0, "x": 10.5, "y": 20 },
                { "type": "pointerDown", "button": 0 },
                { "type": "pointerUp", "button": 0 },
            ],
        }] })
    );
}

fn keys_of(body: &Value) -> Vec<(String, String)> {
    body["actions"][0]["actions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|action| {
            (
                action["type"].as_str().unwrap().to_owned(),
                action["value"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

fn down_up(keys: &[&str]) -> Vec<(String, String)> {
    keys.iter()
        .flat_map(|key| {
            [
                ("keyDown".to_owned(), (*key).to_owned()),
                ("keyUp".to_owned(), (*key).to_owned()),
            ]
        })
        .collect()
}

#[tokio::test]
async fn keys_and_text_are_key_actions() {
    let (classic, commands) = client(|_, _, _| None).await;
    let actions = "POST /session/S/actions";

    classic.press("Enter").await.unwrap();
    assert_eq!(
        keys_of(&body_of(&commands, actions)),
        down_up(&["\u{e006}"])
    );

    classic.insert_text("a中").await.unwrap();
    assert_eq!(keys_of(&body_of(&commands, actions)), down_up(&["a", "中"]));

    // An empty text takes the selected one away.
    classic.insert_text("").await.unwrap();
    assert_eq!(
        keys_of(&body_of(&commands, actions)),
        down_up(&["\u{e003}"])
    );

    let problem = classic.press("F13").await.unwrap_err();
    assert!(problem.contains("F13"), "{problem}");
    let problem = classic.insert_text("a\nb").await.unwrap_err();
    assert!(problem.contains("line break"), "{problem}");
}

/// The script of the sign sets a value after two callbacks of
/// `requestAnimationFrame`, and says `true` only then.
#[tokio::test]
async fn a_drawn_page_is_asked_with_two_animation_frames() {
    let answers = Arc::new(Mutex::new(vec![true, false]));
    let (classic, commands) = client(move |_, path, _| {
        path.ends_with("/execute/sync")
            .then(|| Say::Value(json!(answers.lock().unwrap().pop().unwrap())))
    })
    .await;
    assert_eq!(classic.is_drawn().await, Ok(false));
    assert_eq!(classic.is_drawn().await, Ok(true));
    let script = body_of(&commands, "POST /session/S/execute/sync")["script"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        script.matches("requestAnimationFrame").count(),
        2,
        "{script}"
    );
}

#[tokio::test]
async fn dropping_the_page_ends_the_session() {
    let (classic, commands) = client(|_, _, _| None).await;
    drop(classic);
    assert_eq!(lines(&commands).last().unwrap(), "DELETE /session/S");
}

fn page(classic: Classic) -> Page {
    Page::with_driver(Driver::Classic(classic), true)
}

/// The session ends also when the test fails while the page is there.
#[tokio::test]
async fn a_panic_of_a_test_ends_the_session() {
    let (classic, commands) = client(|_, _, _| None).await;
    let failed = tokio::spawn(async move {
        let page = page(classic);
        page.ensure(false, "nothing").await;
    })
    .await;
    assert!(failed.is_err());
    assert_eq!(lines(&commands).last().unwrap(), "DELETE /session/S");
}

/// A driver that answers the scripts of `Page::click` for a button.
#[tokio::test]
async fn a_click_of_a_page_waits_for_a_drawn_page_and_clicks_the_middle() {
    let (classic, commands) = client(|_, path, body| {
        let script = body["script"].as_str()?;
        path.ends_with("/execute/sync").then(|| {
            if script.contains("getBoundingClientRect") {
                Say::Value(json!([3, 4]))
            } else {
                Say::Value(json!(true))
            }
        })
    })
    .await;
    let page = page(classic);
    page.click("#b").await;
    let sent = lines(&commands);
    let drawn = sent.iter().position(|line| line.ends_with("/execute/sync"));
    let click = sent.iter().position(|line| line.ends_with("/actions"));
    assert!(drawn < click, "{sent:?}");
    let pointer = body_of(&commands, "POST /session/S/actions");
    assert_eq!(pointer["actions"][0]["actions"][0]["x"], 3);
}

#[tokio::test]
async fn a_failure_of_a_page_says_that_safari_shows_no_console() {
    let (classic, _) = client(|_, _, _| None).await;
    let page = page(classic);
    let text = page.describe().await;
    assert!(text.contains("no console"), "{text}");
}

#[tokio::test]
async fn set_files_of_safari_panics_and_sends_nothing() {
    let (classic, commands) = client(|_, _, _| None).await;
    let page = page(classic);
    let before = lines(&commands).len();
    let failed = tokio::spawn(async move {
        page.set_files("#photo", &[PathBuf::from("/a.jpg")]).await;
    })
    .await;
    let message = message(failed.expect_err("it must not pass"));
    assert!(
        message.contains("`safari` cannot use `set_files`"),
        "{message}"
    );
    assert!(message.contains("ADR 0029"), "{message}");
    // Only the end of the session of the dropped page.
    assert_eq!(lines(&commands)[before..], ["DELETE /session/S"]);
}

/// A session can fail after the driver started, for example when it closes the
/// connection. What it printed is then all that there is to see.
#[tokio::test]
async fn a_failed_session_shows_the_output_of_the_driver() {
    let (address, _) = driver(|_, path, _| (path == "/session").then_some(Say::Raw(500, "")));
    let output = safari::Output::default();
    output.lock().unwrap().push_str("what the driver printed\n");
    let problem = Classic::session(&address, SHORT, &output)
        .await
        .err()
        .expect("no session");
    assert!(problem.contains("POST /session"), "{problem}");
    assert!(problem.contains("what the driver printed"), "{problem}");
}

/// The text of a panic.
fn message(problem: tokio::task::JoinError) -> String {
    let payload = problem.into_panic();
    match payload.downcast::<String>() {
        Ok(text) => *text,
        Err(payload) => (*payload.downcast::<&str>().expect("a message")).to_owned(),
    }
}

/// A program that only leaves a mark, and then stops.
fn marker() -> (PathBuf, PathBuf) {
    use std::os::unix::fs::PermissionsExt as _;
    let folder = crate::process::new_profile();
    let mark = folder.join("started");
    let program = folder.join("safaridriver");
    let script = format!(
        "#!/bin/sh\ntouch '{}'\necho said on stdout\necho said on stderr >&2\n",
        mark.display()
    );
    std::fs::write(&program, script).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    (program, mark)
}

async fn start(ci: Option<&str>) -> (Result<(), String>, bool) {
    let (program, mark) = marker();
    let folder = program.parent().unwrap().to_owned();
    let places = folder.join("places");
    let ci = ci.map(Into::into);
    let named = Some(program.into_os_string());
    let started = tokio::spawn(async move {
        safari::launch_with(named, ci, &places, None).await;
    })
    .await;
    let result = started.map_err(message);
    let marked = mark.exists();
    let _ = std::fs::remove_dir_all(folder);
    (result, marked)
}

/// Safari opens a window, so it starts only in CI. The program here would
/// leave a mark.
#[tokio::test]
async fn without_ci_nothing_starts() {
    for ci in [None, Some(""), Some("0"), Some("false")] {
        let (result, marked) = start(ci).await;
        let problem = result.expect_err("it must not start");
        assert!(problem.contains("`CI`"), "{ci:?}: {problem}");
        assert!(!marked, "{ci:?}: a program started");
    }
}

/// The check above is not empty: with `CI` the same program does start.
#[tokio::test]
async fn with_ci_the_program_starts() {
    let (result, marked) = start(Some("true")).await;
    let problem = result.expect_err("the program is no driver");
    assert!(problem.contains("stopped at start"), "{problem}");
    // All that it printed is in the failure.
    assert!(problem.contains("said on stdout"), "{problem}");
    assert!(problem.contains("said on stderr"), "{problem}");
    assert!(problem.contains("exit status: 0"), "{problem}");
    assert!(marked);
}

/// A driver can end without a word. The failure then still says how it ended.
#[cfg(unix)]
#[tokio::test]
async fn a_driver_that_ends_says_how() {
    for (end, said) in [("exit 7", "exit status: 7"), ("kill -9 $$", "signal: 9")] {
        let (program, _) = marker();
        std::fs::write(&program, format!("#!/bin/sh\n{end}\n")).unwrap();
        let folder = program.parent().unwrap().to_owned();
        let places = folder.join("places");
        let named = Some(program.into_os_string());
        let started = tokio::spawn(async move {
            safari::launch_with(named, Some("true".into()), &places, None).await;
        })
        .await;
        let problem = message(started.expect_err("it is no driver"));
        assert!(problem.contains(said), "{end}: {problem}");
        let _ = std::fs::remove_dir_all(folder);
    }
}

/// Safari is not a child of its driver, so the guard stops it by its command
/// line. The one here is a shell with that text in its arguments.
#[cfg(unix)]
#[tokio::test]
async fn the_guard_stops_the_automation_process() {
    use std::process::{Command, Stdio};

    let text = format!("weave-test-automation-{}", std::process::id());
    let mut automation = Command::new("/bin/sh")
        // It never ends by itself.
        .args(["-c", "while :; do sleep 1; done", &text])
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let folder = crate::process::new_profile();
    let slot = crate::slots::Slot::acquire(&folder, 1).await;
    let mut sleeper = Command::new("sleep");
    sleeper.arg("30");
    let (process, _stderr) = crate::process::Process::spawn(
        sleeper,
        std::path::Path::new("sleep"),
        crate::process::new_profile(),
        slot,
        Some(&text),
    );
    drop(process);
    let end = Instant::now() + Duration::from_secs(10);
    while automation.try_wait().unwrap().is_none() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(20));
    }
    let signal = automation
        .try_wait()
        .unwrap()
        .and_then(|status| std::os::unix::process::ExitStatusExt::signal(&status));
    let _ = automation.kill();
    let _ = automation.wait();
    let _ = std::fs::remove_dir_all(folder);
    assert_eq!(
        signal,
        Some(9),
        "the process with the text of the automation"
    );
}

/// For the fake safaridriver: the folder where it writes what it got, and how
/// it behaves.
const FAKE: &str = "WEAVE_TEST_FAKE_SAFARIDRIVER";
const MODE: &str = "WEAVE_TEST_FAKE_MODE";
const PORT: &str = "WEAVE_TEST_FAKE_PORT";

/// Not a test by itself: a safaridriver, as a program of its own. It runs until
/// somebody kills it.
#[test]
fn the_fake_safaridriver() {
    let (Some(folder), Ok(port)) = (std::env::var_os(FAKE), std::env::var(PORT)) else {
        return;
    };
    let folder = PathBuf::from(folder);
    let folder_of_log = folder.clone();
    let mode = std::env::var(MODE).unwrap_or_default();
    let log = move |line: String| {
        use std::io::Write as _;
        let mut file = std::fs::File::options()
            .create(true)
            .append(true)
            .open(folder.join("log"))
            .unwrap();
        writeln!(file, "{line}").unwrap();
    };
    // Only the first driver of a folder is slow.
    let slow_before =
        std::fs::read_to_string(folder_of_log.join("log")).is_ok_and(|log| log.contains("start "));
    log(format!("start {}", std::process::id()));
    let slow = Arc::new(AtomicBool::new(slow_before));
    let router = Router::new().fallback(move |method: Method, uri: Uri| {
        let (log, mode, slow) = (log.clone(), mode.clone(), Arc::clone(&slow));
        async move {
            let path = uri.path().to_owned();
            if path != "/status" {
                log(format!("{method} {path}"));
            }
            let session = method == Method::POST && path == "/session";
            if session && mode == "slow first session" && !slow.swap(true, Ordering::SeqCst) {
                std::future::pending::<()>().await;
            }
            if session && mode == "no session" || method == Method::DELETE && mode == "no end" {
                let error = json!({ "value": { "error": "unknown error", "message": mode } });
                return (StatusCode::INTERNAL_SERVER_ERROR, error.to_string());
            }
            let value = if session {
                json!({ "sessionId": "S" })
            } else {
                Value::Null
            };
            (StatusCode::OK, json!({ "value": value }).to_string())
        }
    });
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async move {
        let listener = tokio::net::TcpListener::bind(format!("127.0.0.1:{port}"))
            .await
            .unwrap();
        axum::serve(listener, router).await.unwrap();
    });
}

/// A folder with a program that starts the fake safaridriver.
struct Fake {
    folder: PathBuf,
}

impl Fake {
    fn new(mode: &str) -> Self {
        use std::os::unix::fs::PermissionsExt as _;
        let folder = crate::process::new_profile();
        let program = folder.join("safaridriver");
        let script = format!(
            "#!/bin/sh\necho said by the fake >&2\n\
             {FAKE}='{}' {MODE}='{mode}' {PORT}=\"$2\" \
             exec '{}' --exact classic::tests::the_fake_safaridriver --nocapture\n",
            folder.display(),
            std::env::current_exe().unwrap().display(),
        );
        std::fs::write(&program, script).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        Self { folder }
    }

    async fn page(&self, shared: &Arc<safari::Shared>) -> Classic {
        start_on(shared, &self.folder).await
    }

    fn log(&self) -> Vec<String> {
        let log = std::fs::read_to_string(self.folder.join("log")).unwrap_or_default();
        log.lines().map(str::to_owned).collect()
    }

    /// The process ids of the drivers that started.
    fn started(&self) -> Vec<String> {
        let log = self.log().into_iter();
        log.filter_map(|line| line.strip_prefix("start ").map(str::to_owned))
            .collect()
    }

    /// The lines that begin or end a session, without the rest.
    fn sessions(&self) -> Vec<String> {
        let log = self.log().into_iter();
        log.filter(|line| line == "POST /session" || line == "DELETE /session/S")
            .collect()
    }
}

impl Drop for Fake {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

async fn start_on(shared: &Arc<safari::Shared>, folder: &std::path::Path) -> Classic {
    let program = folder.join("safaridriver").into_os_string();
    let places = folder.join("places");
    Classic::start_on(shared, Some(program), Some("true".into()), &places).await
}

fn alive(pid: &str) -> bool {
    std::process::Command::new("kill")
        .args(["-0", pid])
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap()
        .success()
}

/// Waits until no process has this id.
fn ends(pid: &str) -> bool {
    let end = Instant::now() + Duration::from_secs(10);
    while alive(pid) && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(20));
    }
    !alive(pid)
}

#[cfg(unix)]
#[tokio::test]
async fn two_pages_start_the_program_once() {
    let fake = Fake::new("");
    let shared = Arc::default();
    drop(fake.page(&shared).await);
    drop(fake.page(&shared).await);
    assert_eq!(fake.started().len(), 1, "{:?}", fake.log());
    let once = ["POST /session", "DELETE /session/S"];
    assert_eq!(fake.sessions(), [once, once].concat());
    assert!(alive(&fake.started()[0]), "it stays for the next page");
    assert!(shared.notes().is_empty(), "{:?}", shared.notes());
}

#[cfg(unix)]
#[tokio::test]
async fn a_second_page_waits_for_the_end_of_the_first_session() {
    let fake = Fake::new("");
    let shared: Arc<safari::Shared> = Arc::default();
    let first = fake.page(&shared).await;
    let (other, folder) = (Arc::clone(&shared), fake.folder.clone());
    // As another test: a thread and a runtime of its own.
    let second = std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async { drop(start_on(&other, &folder).await) });
    });
    let end = Instant::now() + Duration::from_secs(10);
    while shared.claims() < 2 && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(shared.claims(), 2, "the second one asks for the driver");
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(fake.sessions(), ["POST /session"], "the second one waits");
    drop(first);
    let end = Instant::now() + Duration::from_secs(10);
    while !second.is_finished() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(second.is_finished(), "the second one got the driver");
    second.join().unwrap();
    let once = ["POST /session", "DELETE /session/S"];
    assert_eq!(fake.sessions(), [once, once].concat());
    assert_eq!(fake.started().len(), 1);
}

#[cfg(unix)]
#[tokio::test]
async fn a_second_page_of_one_test_panics_and_does_not_wait() {
    let fake = Fake::new("");
    let shared: Arc<safari::Shared> = Arc::default();
    let _first = fake.page(&shared).await;
    let (other, folder) = (Arc::clone(&shared), fake.folder.clone());
    let second = tokio::spawn(async move { drop(start_on(&other, &folder).await) });
    let second = tokio::time::timeout(Duration::from_secs(10), second)
        .await
        .expect("it does not wait");
    let problem = message(second.expect_err("it must not pass"));
    assert!(problem.contains("one Safari page"), "{problem}");
}

#[cfg(unix)]
#[tokio::test]
async fn the_page_after_a_panic_works() {
    let fake = Fake::new("");
    let shared: Arc<safari::Shared> = Arc::default();
    let (other, folder) = (Arc::clone(&shared), fake.folder.clone());
    let failed = tokio::spawn(async move {
        let _page = start_on(&other, &folder).await;
        panic!("a test fails");
    })
    .await;
    assert!(failed.is_err());
    drop(fake.page(&shared).await);
    assert_eq!(fake.started().len(), 1);
    assert_eq!(fake.sessions().len(), 4);
}

#[cfg(unix)]
#[tokio::test]
async fn a_driver_that_ended_fails_its_page_and_the_next_one_starts_another() {
    let fake = Fake::new("");
    let shared: Arc<safari::Shared> = Arc::default();
    let page = fake.page(&shared).await;
    let pid = fake.started()[0].clone();
    let killed = std::process::Command::new("kill")
        .args(["-KILL", &pid])
        .status();
    assert!(killed.unwrap().success());
    let end = Instant::now() + Duration::from_secs(10);
    let mut problem = String::new();
    while !problem.contains("signal: 9") && Instant::now() < end {
        problem = page.eval("1").await.err().unwrap_or_default();
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(problem.contains("signal: 9"), "{problem}");
    assert!(problem.contains("said by the fake"), "{problem}");
    drop(page);
    drop(fake.page(&shared).await);
    assert_eq!(fake.started().len(), 2);
    let notes = shared.notes().join("\n");
    assert!(notes.contains("a new safaridriver"), "{notes}");
    assert!(notes.contains("signal: 9"), "{notes}");
}

/// A session that did not start, or did not end, can keep the driver busy.
#[cfg(unix)]
#[tokio::test]
async fn a_failed_session_or_end_stops_the_driver() {
    for mode in ["no session", "no end"] {
        let fake = Fake::new(mode);
        let shared: Arc<safari::Shared> = Arc::default();
        for _ in 0..2 {
            let (other, folder) = (Arc::clone(&shared), fake.folder.clone());
            let page = tokio::spawn(async move { drop(start_on(&other, &folder).await) }).await;
            assert_eq!(page.is_err(), mode == "no session", "{mode}");
        }
        let started = fake.started();
        assert_eq!(started.len(), 2, "{mode}: {:?}", fake.log());
        assert!(ends(&started[0]), "{mode}");
        let notes = shared.notes().join("\n");
        assert!(notes.contains("stopped safaridriver"), "{mode}: {notes}");
    }
}

#[cfg(unix)]
#[tokio::test]
async fn without_ci_the_shared_driver_does_not_start() {
    let fake = Fake::new("");
    let program = fake.folder.join("safaridriver").into_os_string();
    let places = fake.folder.join("places");
    let page = tokio::spawn(async move {
        let shared: Arc<safari::Shared> = Arc::default();
        drop(Classic::start_on(&shared, Some(program), None, &places).await);
    })
    .await;
    let problem = message(page.expect_err("it must not start"));
    assert!(problem.contains("`CI`"), "{problem}");
    assert!(fake.log().is_empty(), "{:?}", fake.log());
}

/// Two pages that one test opens at the same time: neither has the driver yet.
#[cfg(unix)]
#[tokio::test]
async fn two_pages_at_the_same_time_in_one_test_panic_and_do_not_wait() {
    let fake = Fake::new("");
    let shared: Arc<safari::Shared> = Arc::default();
    let (other, folder) = (Arc::clone(&shared), fake.folder.clone());
    let both = tokio::spawn(async move {
        let _ = tokio::join!(start_on(&other, &folder), start_on(&other, &folder));
    });
    let both = tokio::time::timeout(Duration::from_secs(10), both)
        .await
        .expect("they do not wait");
    let problem = message(both.expect_err("it must not pass"));
    assert!(problem.contains("one Safari page"), "{problem}");
    // The next page is not held up.
    drop(fake.page(&shared).await);
}

/// A second page on another thread of one test cannot be told from another
/// test. So the wait has a limit.
#[cfg(unix)]
#[tokio::test]
async fn the_wait_for_the_driver_has_a_limit() {
    let fake = Fake::new("");
    let shared = Arc::new(safari::Shared::with_wait(Duration::from_millis(300)));
    let _first = fake.page(&shared).await;
    let (other, folder) = (Arc::clone(&shared), fake.folder.clone());
    let second = std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async { drop(start_on(&other, &folder).await) });
    });
    let end = Instant::now() + Duration::from_secs(10);
    while !second.is_finished() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(second.is_finished(), "it does not wait for ever");
    assert!(second.join().is_err(), "it must not get the driver");
    let notes = shared.notes().join("\n");
    assert!(notes.contains("waited"), "{notes}");
}

/// The usual case of a driver that ends: between two tests.
#[cfg(unix)]
#[tokio::test]
async fn a_driver_that_ended_between_two_pages_is_replaced() {
    let fake = Fake::new("");
    let shared: Arc<safari::Shared> = Arc::default();
    drop(fake.page(&shared).await);
    let pid = fake.started()[0].clone();
    let killed = std::process::Command::new("kill")
        .args(["-KILL", &pid])
        .status();
    assert!(killed.unwrap().success());
    // It is not reaped yet: it has the state `Z`.
    let running = || {
        let state = std::process::Command::new("ps")
            .args(["-o", "stat=", "-p", &pid])
            .output()
            .unwrap();
        let state = String::from_utf8_lossy(&state.stdout).trim().to_owned();
        !state.is_empty() && !state.starts_with('Z')
    };
    let end = Instant::now() + Duration::from_secs(10);
    while running() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(20));
    }
    drop(fake.page(&shared).await);
    assert_eq!(fake.started().len(), 2);
    let notes = shared.notes().join("\n");
    assert!(notes.contains("so a new safaridriver starts"), "{notes}");
    assert!(notes.contains("signal: 9"), "{notes}");
}

/// A test can give up while the session starts, for example with a time limit.
/// The driver then can have a session that nobody ends.
#[cfg(unix)]
#[tokio::test]
async fn a_start_that_is_given_up_stops_the_driver() {
    let fake = Fake::new("slow first session");
    let shared: Arc<safari::Shared> = Arc::default();
    let given_up = tokio::time::timeout(Duration::from_secs(3), fake.page(&shared)).await;
    assert!(given_up.is_err(), "the first session does not come");
    assert_eq!(fake.sessions(), ["POST /session"]);
    drop(fake.page(&shared).await);
    assert_eq!(fake.started().len(), 2, "{:?}", fake.log());
    let notes = shared.notes().join("\n");
    assert!(notes.contains("stopped safaridriver"), "{notes}");
}

/// Not a test by itself: a test program with a shared driver.
#[tokio::test]
async fn a_program_with_a_shared_driver() {
    let Some(folder) = std::env::var_os("WEAVE_TEST_SHARED") else {
        return;
    };
    // As a `static`: it is never dropped.
    let shared: &'static Arc<safari::Shared> = Box::leak(Box::default());
    drop(start_on(shared, std::path::Path::new(&folder)).await);
    println!("ready");
    if std::env::var_os("WEAVE_TEST_WAIT").is_some() {
        tokio::time::sleep(Duration::from_secs(60)).await;
    }
}

#[cfg(unix)]
#[test]
fn the_driver_ends_with_the_test_program() {
    use std::io::BufRead as _;
    for killed in [false, true] {
        let fake = Fake::new("");
        let mut command = std::process::Command::new(std::env::current_exe().unwrap());
        command
            .args([
                "classic::tests::a_program_with_a_shared_driver",
                "--exact",
                "--nocapture",
            ])
            .env("WEAVE_TEST_SHARED", &fake.folder)
            .stdout(std::process::Stdio::piped());
        if killed {
            command.env("WEAVE_TEST_WAIT", "yes");
        }
        let mut program = command.spawn().unwrap();
        let lines = std::io::BufReader::new(program.stdout.take().unwrap()).lines();
        let mut lines = lines.map_while(Result::ok);
        let ready = lines.by_ref().any(|line| line.ends_with("ready"));
        assert!(ready, "killed: {killed}");
        if killed {
            program.kill().unwrap();
        }
        // The rest of what it prints, so that its pipe stays open.
        lines.for_each(drop);
        program.wait().unwrap();
        assert!(ends(&fake.started()[0]), "killed: {killed}");
    }
}

/// The clock leaves one delay to the browser: the script limit of this driver.
#[test]
fn the_clock_knows_the_script_limit_of_the_driver() {
    let kept = format!("delay === {}) return later(", super::SCRIPT);
    assert!(crate::CLOCK.contains(&kept), "{kept}");
}
