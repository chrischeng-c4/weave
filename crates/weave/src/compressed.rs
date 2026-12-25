//! A static file is compressed one time, and the compressed bytes stay in
//! memory (ADR 0036).

use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Bytes;
use tokio::sync::Semaphore;

#[cfg(test)]
mod tests;

/// The bytes of a static file that Weave read, on the answer that sends them.
#[derive(Clone)]
pub(crate) struct StaticFile(pub(crate) Bytes);

/// How much memory and work the cache may use.
#[derive(Clone, Copy)]
pub(crate) struct Limits {
    /// The compressed bytes that stay.
    pub(crate) bytes: usize,
    pub(crate) entries: usize,
    /// The largest plain file that is kept.
    pub(crate) file: usize,
    /// The files that are compressed at the same time.
    pub(crate) jobs: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            bytes: 32 << 20,
            entries: 1024,
            file: 8 << 20,
            jobs: 2,
        }
    }
}

/// The compressed static files of one router.
pub(crate) struct Cache {
    /// The prefix that the router is nested under, or nothing.
    nest: String,
    limits: Limits,
    permits: Arc<Semaphore>,
    /// The compressed length of each file that is kept.
    kept: Mutex<Vec<usize>>,
    #[cfg(test)]
    encodes: std::sync::atomic::AtomicUsize,
}

impl Cache {
    pub(crate) fn new(nest: String, limits: Limits) -> Arc<Self> {
        Arc::new(Self {
            nest,
            limits,
            permits: Arc::new(Semaphore::new(limits.jobs)),
            kept: Mutex::default(),
            #[cfg(test)]
            encodes: std::sync::atomic::AtomicUsize::new(0),
        })
    }

    /// Puts the cache around `router`.
    pub(crate) fn wrap(self: &Arc<Self>, router: Router) -> Router {
        router
    }

    /// How many files were compressed.
    #[cfg(test)]
    fn encodes(&self) -> usize {
        self.encodes.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// The number and the compressed bytes of the files that are kept.
    #[cfg(test)]
    fn kept(&self) -> (usize, usize) {
        let kept = self.kept.lock().expect("the lock");
        (kept.len(), kept.iter().sum())
    }
}
