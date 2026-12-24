//! The places for browsers on one computer (ADR 0032).

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// The variable that says how many places there are.
const VARIABLE: &str = "WEAVE_BROWSER_LIMIT";

/// The number of places: the value of the variable, or a part of the cores.
fn limit(named: Option<OsString>, cores: usize) -> Result<usize, String> {
    let _ = (named, cores);
    Ok(usize::MAX)
}

/// The number of places on this computer.
pub(crate) fn limit_here() -> usize {
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    limit(std::env::var_os(VARIABLE), cores).unwrap_or_else(|problem| panic!("{problem}"))
}

/// The folder of the places. It is the same for each program, whatever its
/// `TMPDIR` is.
pub(crate) fn folder() -> PathBuf {
    if cfg!(unix) {
        PathBuf::from("/tmp/weave-browser-slots")
    } else {
        std::env::temp_dir().join("weave-browser-slots")
    }
}

/// A place for one browser. Dropping it gives it back.
pub(crate) struct Slot;

impl Slot {
    /// Waits for a place.
    pub(crate) async fn acquire(folder: &Path, limit: usize) -> Self {
        let _ = (folder, limit);
        Self
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::io::{BufRead as _, BufReader};
    use std::process::{Command, Stdio};
    use std::sync::mpsc;
    use std::time::Duration;

    use super::*;

    const HOLD: &str = "WEAVE_TEST_HOLD_A_PLACE";

    /// Waits for a place in another thread, which is another test. It says
    /// when it has one, and gives it back when the test drops the sender.
    pub(crate) fn another_test(
        folder: &Path,
        limit: usize,
    ) -> (mpsc::Receiver<()>, mpsc::Sender<()>) {
        let folder = folder.to_owned();
        let (got, has) = mpsc::channel();
        let (done, wait) = mpsc::channel::<()>();
        std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("a runtime");
            let _slot = runtime.block_on(Slot::acquire(&folder, limit));
            let _ = got.send(());
            let _ = wait.recv();
        });
        (has, done)
    }

    const SOON: Duration = Duration::from_secs(10);
    const NOT_YET: Duration = Duration::from_millis(300);

    #[test]
    fn the_variable_says_the_number_of_places() {
        assert_eq!(limit(None, 10), Ok(2));
        assert_eq!(limit(None, 32), Ok(8));
        assert_eq!(limit(None, 1), Ok(2));
        assert_eq!(limit(Some("1".into()), 10), Ok(1));
        assert_eq!(limit(Some("12".into()), 10), Ok(12));
        for wrong in ["0", "", "-1", "two", "1.5", " 2"] {
            let problem = limit(Some(wrong.into()), 10).unwrap_err();
            assert!(problem.contains(VARIABLE), "{problem}");
            assert!(problem.contains(&format!("`{wrong}`")), "{problem}");
        }
    }

    #[test]
    fn a_test_waits_for_a_place() {
        let folder = crate::process::new_profile();
        let (first, end_first) = another_test(&folder, 2);
        first.recv_timeout(SOON).expect("the first place");
        let (second, end_second) = another_test(&folder, 2);
        second.recv_timeout(SOON).expect("the second place");

        let (third, _end_third) = another_test(&folder, 2);
        assert!(third.recv_timeout(NOT_YET).is_err(), "no third place");

        drop(end_first);
        third.recv_timeout(SOON).expect("the place of the first");
        drop(end_second);
        let _ = std::fs::remove_dir_all(folder);
    }

    #[tokio::test]
    async fn the_pages_of_one_test_share_a_place() {
        let folder = crate::process::new_profile();
        let both = async { tokio::join!(Slot::acquire(&folder, 1), Slot::acquire(&folder, 1)) };
        let slots = tokio::time::timeout(SOON, both)
            .await
            .expect("a test must not wait for itself");
        let (other, _end) = another_test(&folder, 1);
        assert!(other.recv_timeout(NOT_YET).is_err(), "the place is taken");
        drop(slots);
        other.recv_timeout(SOON).expect("the place is free");
        let _ = std::fs::remove_dir_all(folder);
    }

    /// Not a test by itself: the program of the next one.
    #[tokio::test]
    async fn a_program_that_holds_a_place() {
        let Some(folder) = std::env::var_os(HOLD) else {
            return;
        };
        let _slot = Slot::acquire(Path::new(&folder), 1).await;
        println!("held");
        tokio::time::sleep(Duration::from_secs(60)).await;
    }

    #[test]
    fn a_killed_program_gives_its_place_back() {
        let folder = crate::process::new_profile();
        let mut holder = Command::new(std::env::current_exe().expect("the test program"))
            .args([
                "slots::tests::a_program_that_holds_a_place",
                "--exact",
                "--nocapture",
            ])
            .env(HOLD, &folder)
            .stdout(Stdio::piped())
            .spawn()
            .expect("the test program");
        let lines = BufReader::new(holder.stdout.take().expect("a pipe")).lines();
        let held = lines
            .map_while(Result::ok)
            .any(|line| line.ends_with("held"));
        let (waiting, _end) = another_test(&folder, 1);
        let early = waiting.recv_timeout(NOT_YET).is_ok();

        // `kill` of the standard library sends `SIGKILL`.
        holder.kill().expect("the holder runs");
        holder.wait().expect("the holder ends");

        assert!(held, "the holder had the place");
        assert!(!early, "the place was taken");
        waiting.recv_timeout(SOON).expect("the place is free");
        let _ = std::fs::remove_dir_all(folder);
    }
}
