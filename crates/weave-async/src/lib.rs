//! Timers and futures for islands and desktop views.
//!
//! One [`Driver`] runs on every platform, and a [`Host`] gives it the time.
//! [`load`] gets a value from an async function of the app, with a time limit
//! and a [`Cancel`] signal. [`write()`] and [`write_each`] send a change one
//! time. [`timeout`], [`interval`], [`debounce`] and [`load`] stop with the
//! scope that made them, and a write goes on. In the browser the host of the
//! page is there from the start. Without a driver, as on a server, nothing
//! runs and nothing is kept.
//! A native test moves the time with [`testing::TestClock`] and answers the
//! calls of a load or a write with [`testing::Calls`].
//! [ADR 0028](https://github.com/chrischeng-c4/weave/blob/main/docs/adr/0028-loading-and-timers.md)
//! gives the design.

mod call;
mod cancel;
mod debounce;
mod driver;
mod handle;
mod load;
mod runs;
mod state;
mod timer;
mod write;
mod write_each;

pub mod testing;

pub use cancel::{Cancel, CancelFlag, Failure, Progress};
pub use debounce::{Debounce, debounce};
pub use driver::{Driver, Host};
pub use load::{Load, load};
pub use timer::{Timer, interval, timeout};
pub use write::{Write, write};
pub use write_each::{WriteEach, write_each};
