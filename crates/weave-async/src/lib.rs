//! Timers and futures for islands and desktop views.
//!
//! One [`Driver`] runs on every platform, and a [`Host`] gives it the time.
//! [`timeout`], [`interval`] and [`debounce`] stop with the scope that made
//! them. In the browser the host of the page is there from the start. Without
//! a driver, as on a server, nothing runs and nothing is kept.
//! A native test moves the time with [`testing::TestClock`].
//! [ADR 0028](https://github.com/chrischeng-c4/weave/blob/main/docs/adr/0028-loading-and-timers.md)
//! gives the design.

mod debounce;
mod driver;
mod handle;
mod timer;

#[cfg(all(target_arch = "wasm32", feature = "browser-test-hooks"))]
#[doc(hidden)]
pub mod hooks;
pub mod testing;

pub use debounce::{Debounce, debounce};
pub use driver::{Driver, Host};
pub use timer::{Timer, interval, timeout};
