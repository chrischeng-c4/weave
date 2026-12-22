//! `write` and `write_each`: a change that the app sends, once for each run.
//!
//! Stub: the signatures only. The next commit has the code.

use std::future::Future;
use std::marker::PhantomData;
use std::time::Duration;

use weave_reactive::ReadSignal;

use crate::cancel::{Cancel, Failure};

/// One write. It has no `retry`, no `reload`, no `gather` and no key.
///
/// ```compile_fail,E0599
/// let save = weave_async::write(|(): (), _| async { Ok::<(), ()>(()) });
/// save.retry(|_, _| None);
/// ```
///
/// ```compile_fail,E0599
/// let save = weave_async::write(|(): (), _| async { Ok::<(), ()>(()) });
/// save.reload();
/// ```
///
/// ```compile_fail,E0599
/// let save = weave_async::write(|(): (), _| async { Ok::<(), ()>(()) });
/// let _ = save.gather(std::time::Duration::ZERO);
/// ```
pub struct Write<I, T, E>(PhantomData<(I, T, E)>);

impl<I, T, E> Clone for Write<I, T, E> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<I, T, E> Copy for Write<I, T, E> {}

/// Makes a write of `send`.
pub fn write<I, T, E, F>(send: impl Fn(I, Cancel) -> F + 'static) -> Write<I, T, E>
where
    I: Clone + 'static,
    T: 'static,
    E: 'static,
    F: Future<Output = Result<T, E>> + 'static,
{
    let _ = send;
    unimplemented!("write")
}

impl<I: Clone + 'static, T: 'static, E: 'static> Write<I, T, E> {
    /// Stub.
    pub fn time_limit(self, _: Duration) -> Self {
        unimplemented!("time_limit")
    }

    /// Stub.
    pub fn on_done(self, _: impl FnMut(&I, &Result<T, Failure<E>>) + 'static) -> Self {
        unimplemented!("on_done")
    }

    /// Stub.
    #[must_use]
    pub fn value(self) -> ReadSignal<Option<T>> {
        unimplemented!("value")
    }

    /// Stub.
    #[must_use]
    pub fn error(self) -> ReadSignal<Option<Failure<E>>> {
        unimplemented!("error")
    }

    /// Stub.
    #[must_use]
    pub fn running(self) -> ReadSignal<bool> {
        unimplemented!("running")
    }

    /// Stub.
    pub fn run(self, _: I) -> bool {
        unimplemented!("run")
    }

    /// Stub.
    pub fn cancel(self) {
        unimplemented!("cancel")
    }
}

/// One write for many things, one key at a time. It has no `retry`, no
/// `reload`, no `gather` and no signals `value` and `error`.
///
/// ```compile_fail,E0599
/// let save = weave_async::write_each(|n: &u32| *n, |_: u32, _| async { Ok::<(), ()>(()) });
/// save.retry(|_, _| None);
/// ```
///
/// ```compile_fail,E0599
/// let save = weave_async::write_each(|n: &u32| *n, |_: u32, _| async { Ok::<(), ()>(()) });
/// save.reload();
/// ```
///
/// ```compile_fail,E0599
/// let save = weave_async::write_each(|n: &u32| *n, |_: u32, _| async { Ok::<(), ()>(()) });
/// let _ = save.gather(std::time::Duration::ZERO);
/// ```
pub struct WriteEach<K, I, T, E>(PhantomData<(K, I, T, E)>);

impl<K, I, T, E> Clone for WriteEach<K, I, T, E> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<K, I, T, E> Copy for WriteEach<K, I, T, E> {}

/// Makes a write of `send` for each key of `key`.
pub fn write_each<K, I, T, E, F>(
    key: impl Fn(&I) -> K + 'static,
    send: impl Fn(I, Cancel) -> F + 'static,
) -> WriteEach<K, I, T, E>
where
    K: Clone + PartialEq + 'static,
    I: Clone + 'static,
    T: 'static,
    E: 'static,
    F: Future<Output = Result<T, E>> + 'static,
{
    let _ = (key, send);
    unimplemented!("write_each")
}

impl<K, I, T, E> WriteEach<K, I, T, E>
where
    K: Clone + PartialEq + 'static,
    I: Clone + 'static,
    T: 'static,
    E: 'static,
{
    /// Stub.
    pub fn time_limit(self, _: Duration) -> Self {
        unimplemented!("time_limit")
    }

    /// Stub.
    pub fn on_done(self, _: impl FnMut(&I, &Result<T, Failure<E>>) + 'static) -> Self {
        unimplemented!("on_done")
    }

    /// Stub.
    pub fn running(self, _: &K) -> Option<I> {
        unimplemented!("running")
    }

    /// Stub.
    pub fn run(self, _: I) -> bool {
        unimplemented!("run")
    }

    /// Stub.
    pub fn cancel(self, _: &K) {
        unimplemented!("cancel")
    }
}
