//! The timers and futures of one thread.

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

/// What a platform gives the driver.
pub trait Host {
    /// The time since any fixed point. It never goes back.
    fn now(&self) -> Duration;
    /// Run the driver at this time. A new call replaces the last one.
    fn wake_at(&self, due: Option<Duration>);
    /// Asks for a run of the driver soon, from any thread.
    fn waker(&self) -> Arc<dyn Fn() + Send + Sync>;
}

/// The timers and futures of one host.
#[derive(Clone)]
pub struct Driver;

impl Driver {
    pub fn new(_host: impl Host + 'static) -> Self {
        unimplemented!()
    }

    /// Makes this the driver of the thread while `f` runs.
    pub fn enter<R>(&self, _f: impl FnOnce() -> R) -> R {
        unimplemented!()
    }

    /// One run: what is ready and what is due.
    pub fn run(&self) {
        unimplemented!()
    }

    pub(crate) fn current() -> Option<Self> {
        unimplemented!()
    }

    pub(crate) fn spawn(&self, _future: impl Future<Output = ()> + 'static) -> u64 {
        unimplemented!()
    }

    pub(crate) fn cancel(&self, _task: u64) {
        unimplemented!()
    }
}

#[cfg(test)]
mod tests;
