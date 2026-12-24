//! A browser ends with its test program, also when the program is ended from
//! outside (ADR 0034).

#![cfg(unix)]

use std::collections::HashSet;
use std::io::{BufRead as _, BufReader};
use std::os::unix::process::CommandExt as _;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use weave_browser_test::Page;

const OPEN: &str = "WEAVE_TEST_OPEN_A_PAGE";

/// Not a test by itself: the program of the tests below.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_program_with_a_page() {
    if std::env::var_os(OPEN).is_none() {
        return;
    }
    let _page = Page::open().await;
    println!("\nopen");
    tokio::time::sleep(Duration::from_secs(60)).await;
}

/// Each process with its group. A helper of a browser does not name the
/// profile in its command line, so the tests look at the groups too.
fn all_processes() -> Vec<(u32, u32)> {
    let output = Command::new("ps")
        .args(["-A", "-o", "pid=,pgid="])
        .output()
        .expect("the list of processes");
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace().map(str::parse::<u32>);
            Some((words.next()?.ok()?, words.next()?.ok()?))
        })
        .collect::<Vec<(u32, u32)>>()
}

/// The pids in these process groups.
fn members(groups: &HashSet<u32>) -> Vec<u32> {
    all_processes()
        .into_iter()
        .filter(|(_, group)| groups.contains(group))
        .map(|(pid, _)| pid)
        .collect()
}

/// The processes and the profiles of the browsers of one test program.
fn left(program: u32) -> (Vec<u32>, Vec<PathBuf>) {
    let name = format!("weave-browser-{program}-");
    let output = Command::new("ps")
        .args(["-A", "-ww", "-o", "pid=,command="])
        .output()
        .expect("the list of processes");
    let processes = String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter(|line| line.contains(&name))
        .filter_map(|line| line.split_whitespace().next()?.parse().ok())
        .collect();
    let profiles = std::fs::read_dir(std::env::temp_dir())
        .expect("the folder for temporary files")
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| path.to_string_lossy().contains(&name))
        .collect();
    (processes, profiles)
}

fn leaves_nothing(signal: &str, whole_group: bool) {
    let mut program = Command::new(std::env::current_exe().expect("the test program"))
        .args([
            "a_program_with_a_page",
            "--exact",
            "--ignored",
            "--nocapture",
        ])
        .env(OPEN, "1")
        .process_group(0)
        .stdout(Stdio::piped())
        .spawn()
        .expect("the test program");
    let id = program.id();
    let open = BufReader::new(program.stdout.take().expect("a pipe"))
        .lines()
        .map_while(Result::ok)
        .any(|line| line == "open");
    let (processes, profiles) = left(id);
    let groups: HashSet<u32> = all_processes()
        .into_iter()
        .filter(|(pid, _)| processes.contains(pid))
        .map(|(_, group)| group)
        .collect();

    let target = if whole_group {
        format!("-{id}")
    } else {
        id.to_string()
    };
    let sent = Command::new("kill")
        .args(["-s", signal, "--", &target])
        .status()
        .expect("the program `kill`");
    let status = program.wait().expect("the program ends");
    // Not by itself: a signal that is ignored would test nothing.
    let number = match signal {
        "INT" => 2,
        "TERM" => 15,
        _ => 9,
    };
    assert_eq!(
        std::os::unix::process::ExitStatusExt::signal(&status),
        Some(number),
        "kill -s {signal}"
    );
    assert!(open && sent.success(), "the page was open");
    assert!(
        !processes.is_empty() && !profiles.is_empty(),
        "a browser ran"
    );

    let end = Instant::now() + Duration::from_secs(10);
    let look = || {
        let (mut processes, profiles) = left(id);
        processes.extend(members(&groups));
        processes.sort_unstable();
        processes.dedup();
        (processes, profiles)
    };
    let mut rest = look();
    while (!rest.0.is_empty() || !rest.1.is_empty()) && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(50));
        rest = look();
    }
    // Only the browser of the program that this test started.
    for pid in &rest.0 {
        let _ = Command::new("kill")
            .args(["-s", "KILL", &pid.to_string()])
            .status();
    }
    for profile in &rest.1 {
        let _ = std::fs::remove_dir_all(profile);
    }
    assert_eq!(rest, (Vec::new(), Vec::new()), "kill -s {signal}");
}

#[test]
#[ignore = "needs Chromium or Firefox"]
fn ctrl_c_stops_the_browser() {
    leaves_nothing("INT", true);
}

#[test]
#[ignore = "needs Chromium or Firefox"]
fn sigterm_stops_the_browser() {
    leaves_nothing("TERM", false);
}

#[test]
#[ignore = "needs Chromium or Firefox"]
fn kill_9_stops_the_browser() {
    leaves_nothing("KILL", false);
}
