//! What the browser tests of this repository need before `load` and `write`
//! are there. Not a public API.

use std::future::Future;

use crate::driver::Driver;

/// Polls `future` with the driver of the thread. Without one it is dropped.
pub fn spawn(future: impl Future<Output = ()> + 'static) {
    if let Some(driver) = Driver::current() {
        driver.spawn(future);
    }
}
