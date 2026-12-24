//! The places for browsers on one computer (ADR 0034).
//!
//! A place is a lock of the operating system on a file. The system gives the
//! lock back when the last process that has the file open ends.

use std::collections::HashMap;
use std::ffi::OsString;
use std::fs::{File, TryLockError};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, LazyLock, Mutex, PoisonError, Weak};
use std::thread::ThreadId;
use std::time::Duration;

/// The variable that says how many places there are.
const VARIABLE: &str = "WEAVE_BROWSER_LIMIT";

/// How often a test that waits looks again.
const AGAIN: Duration = Duration::from_millis(50);

/// The place that the test of each thread has.
type Held = HashMap<(ThreadId, PathBuf), Weak<File>>;

static HELD: LazyLock<Mutex<Held>> = LazyLock::new(Mutex::default);

/// The number of places: the value of the variable, or a part of the cores.
fn limit(named: Option<OsString>, cores: usize) -> Result<usize, String> {
    let Some(named) = named else {
        return Ok((cores / 4).max(2));
    };
    named
        .to_str()
        .and_then(|text| text.parse().ok())
        .filter(|places| *places > 0)
        .ok_or_else(|| {
            format!(
                "{VARIABLE} is `{}`. It must be a whole number of 1 or more",
                named.display()
            )
        })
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

/// Makes the folder, so that each user of the computer can use it.
fn prepare(folder: &Path) {
    if std::fs::create_dir(folder).is_ok() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let all = std::fs::Permissions::from_mode(0o1777);
            let _ = std::fs::set_permissions(folder, all);
        }
    }
}

/// The file of one place. A lock needs no right to write, so the file of
/// another user works too.
fn open(path: &Path) -> std::io::Result<File> {
    File::open(path).or_else(|_| {
        let file = File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)?;
        #[cfg(unix)]
        {
            // Whatever the `umask` of this user is.
            use std::os::unix::fs::PermissionsExt as _;
            let _ = file.set_permissions(std::fs::Permissions::from_mode(0o644));
        }
        Ok(file)
    })
}

/// Locks a file when no other holder has it.
fn lock(path: &Path) -> Option<File> {
    let file = open(path).unwrap_or_else(|error| panic!("cannot open {}: {error}", path.display()));
    match file.try_lock() {
        Ok(()) => Some(file),
        Err(TryLockError::WouldBlock) => None,
        Err(TryLockError::Error(error)) => panic!("cannot lock {}: {error}", path.display()),
    }
}

/// A free place, locked. The highest one comes first: the low places are the
/// only ones of a program with a low limit.
fn free(folder: &Path, limit: usize) -> Option<File> {
    (0..limit)
        .rev()
        .find_map(|number| lock(&folder.join(format!("slot-{number}"))))
}

/// A place for one browser. Dropping it gives it back, when no other holder of
/// the file is left.
pub(crate) struct Slot(Arc<File>);

impl Slot {
    /// Waits for a place. A test that has one already shares it: it would wait
    /// for itself. libtest runs each test on a thread of its own.
    pub(crate) async fn acquire(folder: &Path, limit: usize) -> Self {
        prepare(folder);
        let test = (std::thread::current().id(), folder.to_owned());
        let mut waited = Duration::ZERO;
        // Only the holder of the turn takes a place, so a test that waits is
        // before each test that comes after it. Each limit has a turn of its
        // own: a low limit must not hold back a program with a high one.
        let queue = folder.join(format!("queue-{limit}"));
        let mut turn = None;
        loop {
            {
                let mut held = HELD.lock().unwrap_or_else(PoisonError::into_inner);
                if let Some(file) = held.get(&test).and_then(Weak::upgrade) {
                    return Self(file);
                }
                turn = turn.or_else(|| lock(&queue));
                if turn.is_some()
                    && let Some(file) = free(folder, limit)
                {
                    let file = Arc::new(file);
                    held.insert(test, Arc::downgrade(&file));
                    return Self(file);
                }
            }
            tokio::time::sleep(AGAIN).await;
            waited += AGAIN;
            if waited == Duration::from_secs(5) {
                // Past the capture of libtest, so that a person sees it.
                let _ = writeln!(
                    std::io::stderr(),
                    "waiting for one of {limit} places for a browser ({VARIABLE})"
                );
            }
        }
    }

    /// The file of the place, for a process that keeps it while it runs.
    pub(crate) fn keep(&self) -> Stdio {
        self.0
            .try_clone()
            .unwrap_or_else(|error| panic!("cannot keep the place: {error}"))
            .into()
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

    /// A test that ends and the next one of its program must not pass a test
    /// of another program that waits.
    #[test]
    fn a_test_that_waits_is_the_next_one() {
        let folder = crate::process::new_profile();
        for _ in 0..5 {
            let (first, end_first) = another_test(&folder, 1);
            first.recv_timeout(SOON).expect("the only place");
            let (waiting, end_waiting) = another_test(&folder, 1);
            assert!(waiting.recv_timeout(NOT_YET).is_err(), "it waits");

            drop(end_first);
            let (late, end_late) = another_test(&folder, 1);
            waiting.recv_timeout(SOON).expect("the one that waited");
            assert!(late.try_recv().is_err(), "the late one waits");
            drop(end_waiting);
            late.recv_timeout(SOON).expect("the late one");
            drop(end_late);
        }
        let _ = std::fs::remove_dir_all(folder);
    }

    /// A program with a low limit has only the low places.
    #[test]
    fn a_high_limit_leaves_the_low_places_free() {
        let folder = crate::process::new_profile();
        let (high, end_high) = another_test(&folder, 2);
        high.recv_timeout(SOON).expect("one of two places");

        let (low, end_low) = another_test(&folder, 1);
        low.recv_timeout(SOON)
            .expect("the only place of a low limit");
        drop((end_high, end_low));
        let _ = std::fs::remove_dir_all(folder);
    }

    /// Another user of the computer must be able to lock the same files.
    #[cfg(unix)]
    #[test]
    fn each_user_can_read_the_files_of_the_places() {
        use std::os::unix::fs::PermissionsExt as _;

        let folder = crate::process::new_profile().join("slots");
        let program = std::env::current_exe().expect("the test program");
        let mut holder = Command::new("/bin/sh")
            .args(["-c", "umask 077; exec \"$0\" \"$@\""])
            .arg(program)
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
        holder.kill().expect("the holder runs");
        holder.wait().expect("the holder ends");

        assert!(held, "the holder had the place");
        for file in std::fs::read_dir(&folder).expect("the places") {
            let file = file.expect("a file").path();
            let mode = std::fs::metadata(&file)
                .expect("its mode")
                .permissions()
                .mode();
            assert_eq!(mode & 0o444, 0o444, "{}", file.display());
        }
        let _ = std::fs::remove_dir_all(folder.parent().expect("a folder"));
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
