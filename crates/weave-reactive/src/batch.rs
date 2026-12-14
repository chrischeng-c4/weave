//! Deferred, deduplicated execution of reactive effects.

use crate::effect;
use crate::runtime::{self, Runtime};

/// Defers and deduplicates reactive updates until the outermost `batch` exits.
///
/// Nested calls increment a thread-local batch depth; subscriber effects and
/// memos run once when the outermost `batch` returns. If `f` panics, the batch
/// depth is still decremented during unwind so subsequent reactive writes on
/// the thread continue to work normally.
pub fn batch<R>(f: impl FnOnce() -> R) -> R {
    runtime::with(|runtime| {
        runtime.batch_depth += 1;
    });

    struct BatchGuard;
    impl Drop for BatchGuard {
        fn drop(&mut self) {
            let exited_outermost = runtime::with(|runtime| {
                runtime.batch_depth -= 1;
                let outermost = runtime.batch_depth == 0;
                if outermost && std::thread::panicking() {
                    runtime.clear_pending();
                }
                outermost
            });
            if exited_outermost && !std::thread::panicking() {
                flush();
            }
        }
    }

    let _guard = BatchGuard;
    f()
}

pub(crate) fn flush() {
    let should_flush = runtime::with(|runtime| {
        if runtime.batch_depth > 0 || runtime.flushing {
            return false;
        }
        runtime.flushing = true;
        true
    });
    if !should_flush {
        return;
    }

    struct FlushGuard;
    impl Drop for FlushGuard {
        fn drop(&mut self) {
            runtime::with(|runtime| {
                runtime.flushing = false;
                if std::thread::panicking() {
                    runtime.clear_pending();
                }
            });
        }
    }

    let _guard = FlushGuard;
    while let Some(id) = runtime::with(Runtime::pop_pending) {
        effect::run(id);
    }
}
