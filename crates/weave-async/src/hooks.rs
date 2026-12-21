//! What the browser tests of this repository need before `load` and `write`
//! are there. Not a public API.
//!
//! Cargo unifies the features of one build. So a build of several packages for
//! wasm32, for example `-p events -p hello` or the whole workspace, turns the
//! feature `browser-test-hooks` on for `hello` too. Issue 146 removes the
//! feature and this module.

use std::future::Future;

use crate::driver::Driver;

/// Polls `future` with the driver of the thread. Without one it is dropped.
pub fn spawn(future: impl Future<Output = ()> + 'static) {
    if let Some(driver) = Driver::current() {
        driver.spawn(future);
    }
}
