//! Integration tests of the driver, the timers and the test clock.

mod debounce;
mod host;
mod load;
mod progress;
mod sign_in;
mod timers;
mod without_host;
mod write;
mod write_each;

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use weave_async::testing::{Call, Calls, TestClock};
use weave_reactive::scope;

/// What a call of an app gives.
pub type Answer = Result<u32, &'static str>;

pub const fn secs(secs: u64) -> Duration {
    Duration::from_secs(secs)
}

pub const fn millis(millis: u64) -> Duration {
    Duration::from_millis(millis)
}

pub type Log = Rc<RefCell<Vec<u32>>>;

/// A list, and a function that adds to it.
pub fn log() -> (Log, impl Fn(u32) + Clone + 'static) {
    let seen = Log::default();
    let into = Rc::clone(&seen);
    (seen, move |entry| into.borrow_mut().push(entry))
}

/// Runs `test` in a scope, with a clock and the calls of the app.
pub fn with_clock<I: 'static>(test: impl FnOnce(&TestClock, &Calls<I, Answer>)) {
    let clock = TestClock::install();
    let api = Calls::new();
    let ((), owner) = scope(|| test(&clock, &api));
    owner.dispose();
}

pub fn next<I: 'static>(api: &Calls<I, Answer>) -> Call<I, Answer> {
    api.next().expect("a call")
}
