//! For native tests: a clock that moves only when the test says so.

use std::time::Duration;

/// The time of a native test.
pub struct TestClock;

impl TestClock {
    pub fn install() -> Self {
        unimplemented!()
    }

    pub fn advance(&self, _by: Duration) {
        unimplemented!()
    }

    pub fn run_due(&self) {
        unimplemented!()
    }
}

/// The number of timers, futures and handles that are kept.
pub fn kept() -> usize {
    unimplemented!()
}
