//! Integration tests of the driver, the timers and the test clock.

mod account;
mod debounce;
mod host;
mod load;
mod timers;
mod without_host;
mod write;
mod write_each;

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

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
