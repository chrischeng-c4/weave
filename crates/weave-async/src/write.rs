//! `write` and `write_each`: a change that the app sends, once for each run.
//!
//! Weave never sends a write again (ADR 0028, decision 22): `send` is called in
//! `run`, one time for each `run` that gives `true`. The end of the scope does
//! not cancel a write (decision 26).

use std::cell::{Cell, RefCell};
use std::future::Future;
use std::rc::Rc;
use std::time::Duration;

use weave_reactive::{ReadSignal, batch, untrack};

use crate::call::{Answer, Call};
use crate::cancel::{Cancel, Failure};
use crate::driver::Driver;
use crate::handle::Handle;
use crate::state::{Pair, State};

/// The time limit of a write that has no other.
const LIMIT: Duration = Duration::from_secs(60);

type Function<I, T, E> = Rc<dyn Fn(I, Cancel) -> Answer<Result<T, E>>>;

type OnDone<I, T, E> = Rc<RefCell<dyn FnMut(&I, &Result<T, Failure<E>>)>>;

/// The function of `on_done`. The end of the scope takes it away.
type Done<I, T, E> = RefCell<Option<OnDone<I, T, E>>>;

fn function<I, T, E, F>(send: impl Fn(I, Cancel) -> F + 'static) -> Function<I, T, E>
where
    F: Future<Output = Result<T, E>> + 'static,
{
    Rc::new(move |input, cancel| Box::pin(send(input, cancel)) as Answer<Result<T, E>>)
}

fn result_of<T, E>(answer: Option<Result<T, E>>) -> Result<T, Failure<E>> {
    match answer {
        Some(answer) => answer.map_err(Failure::Failed),
        None => Err(Failure::TimedOut),
    }
}

/// `on_done` can end the scope, which takes the function out of its place, and
/// it can panic. So it runs from a copy, with no borrow of the place.
fn tell<I, T, E>(done: &Done<I, T, E>, input: &I, result: &Result<T, Failure<E>>) {
    let done = done.borrow().clone();
    if let Some(done) = done {
        (done.borrow_mut())(input, result);
    }
}

/// The end of the scope: nothing is written to its signals any more, and
/// `on_done` is not told. The call goes on.
fn end<I, T, E>(alive: &Cell<bool>, done: &Done<I, T, E>) {
    alive.set(false);
    // The function holds code of the app: it is dropped after the borrow.
    let old = done.take();
    drop(old);
}

/// Marks a run as going on, and frees it again when `send` panics.
struct Starting<'a> {
    busy: &'a Cell<bool>,
    started: bool,
}

impl Drop for Starting<'_> {
    fn drop(&mut self) {
        if !self.started {
            self.busy.set(false);
        }
    }
}

struct WriteCore<I, T, E> {
    driver: Driver,
    send: Function<I, T, E>,
    limit: Cell<Duration>,
    call: RefCell<Option<Call>>,
    /// From the start of `run` to the end of the call.
    busy: Cell<bool>,
    done: Done<I, T, E>,
    /// The scope is there, and with it the signals.
    alive: Cell<bool>,
    state: State<T, E>,
}

/// One write: a change that the app sends, once for each [`run`](Write::run).
/// It is `Copy`, as a signal is.
///
/// It has `on_done`, `time_limit`, `cancel` and the three signals `value`,
/// `error` and `running`. It has no `retry`, no `reload`, no `gather` and no
/// key, so no setting makes Weave send a write again. A time limit does not say
/// that the server did nothing: the app should load again to see.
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
pub struct Write<I, T, E> {
    core: Handle<WriteCore<I, T, E>>,
    state: State<T, E>,
}

impl<I, T, E> Clone for Write<I, T, E> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<I, T, E> Copy for Write<I, T, E> {}

/// Makes a write. `send(input, cancel)` gives the future of the request. It is
/// called in [`Write::run`], and its future is polled at the next step of the
/// driver. Weave never calls it again by itself.
///
/// The end of the running scope does not cancel the call: it goes on to its
/// answer or its time limit, and nobody is told. [`Write::cancel`] stops it.
/// So `send` takes what it needs from its input, and must not read a signal of
/// its scope after an `await`. Where the answer matters after a dialog closes,
/// make the write in the island and not in the dialog.
///
/// Without a driver, as on a server, nothing runs: `run` gives `false`.
///
/// ```
/// use std::time::Duration;
/// use weave_async::write;
///
/// let save = write(|name: String, _cancel| async move { Ok::<usize, ()>(name.len()) })
///     .time_limit(Duration::from_secs(10))
///     .on_done(|_name, _result| {});
/// // On a server, and here without a clock, nothing runs.
/// assert!(!save.run("task".to_string()));
/// ```
pub fn write<I, T, E, F>(send: impl Fn(I, Cancel) -> F + 'static) -> Write<I, T, E>
where
    I: Clone + 'static,
    T: 'static,
    E: 'static,
    F: Future<Output = Result<T, E>> + 'static,
{
    let state = State::new();
    let handle = Handle::new();
    // Without a driver nothing is kept: a server has no use for the handle.
    if let Some(driver) = Driver::current() {
        let core = Rc::new(WriteCore {
            driver: driver.clone(),
            send: function(send),
            limit: Cell::new(LIMIT),
            call: RefCell::new(None),
            busy: Cell::new(false),
            done: RefCell::new(None),
            alive: Cell::new(true),
            state,
        });
        handle.keep(&driver, &core, |core| end(&core.alive, &core.done));
    }
    Write {
        core: handle,
        state,
    }
}

impl<I: Clone + 'static, T: 'static, E: 'static> Write<I, T, E> {
    /// The time that each call has, from the start of `send`. It is 60 seconds
    /// without this, and `Duration::MAX` is no limit, for example for a large
    /// upload. A run that goes on keeps its limit.
    pub fn time_limit(self, limit: Duration) -> Self {
        if let Some(core) = self.core.get() {
            core.limit.set(limit);
        }
        self
    }

    /// Runs `f` one time for each result, also for a time limit, in the batch
    /// that writes the state. `f` gets the input, so that it knows which run
    /// ended. It can reload a list, close its own dialog and call
    /// [`run`](Write::run) again: the state is then that of the newer run.
    /// `value` and `error` get the result after `f`, in the same batch.
    ///
    /// `f` does not run after the end of the scope or after
    /// [`cancel`](Write::cancel).
    pub fn on_done(self, f: impl FnMut(&I, &Result<T, Failure<E>>) + 'static) -> Self {
        if let Some(core) = self.core.get() {
            let old = core.done.replace(Some(Rc::new(RefCell::new(f))));
            drop(old);
        }
        self
    }

    /// The answer of the last run. A new run clears it.
    #[must_use]
    pub fn value(self) -> ReadSignal<Option<T>> {
        self.state.value.0
    }

    /// Why the last run failed. A new run clears it.
    #[must_use]
    pub fn error(self) -> ReadSignal<Option<Failure<E>>> {
        self.state.error.0
    }

    /// Whether a call is on its way.
    #[must_use]
    pub fn running(self) -> ReadSignal<bool> {
        self.state.running.0
    }

    /// Sends `input` now, and clears the last `value` and `error`. It gives
    /// `false`, and sends nothing, while the last run goes on, after the end of
    /// the scope and without a driver. Several things at a time are
    /// [`write_each`].
    pub fn run(self, input: I) -> bool {
        let Some(core) = self.core.get() else {
            return false;
        };
        if core.busy.replace(true) {
            return false;
        }
        // `send` is code of the app: a panic there must not block the next run.
        let mut starting = Starting {
            busy: &core.busy,
            started: false,
        };
        let (finished, sent) = (Rc::clone(&core), input.clone());
        let call = Call::start_now(
            &core.driver,
            core.limit.get(),
            |cancel| (core.send)(input, cancel),
            move |driver, answer| finished.finish(driver, &sent, answer),
        );
        starting.started = true;
        let old = core.call.replace(Some(call));
        drop(old);
        // `send` can have ended the scope: the call is on its way, and there
        // are no signals to write.
        if core.alive.get() {
            batch(|| {
                self.state.value.1.set(None);
                self.state.set_error(None);
                self.state.set_running(true);
            });
        }
        true
    }

    /// Stops the call as a time limit does: the flag, the functions of
    /// `on_cancel`, then the drop of the future. `running` is `false`, `value`
    /// and `error` stay empty, `on_done` does not run, and
    /// [`run`](Write::run) works again. The server can still have done it. It
    /// does nothing without a call and after the end of the scope.
    pub fn cancel(self) {
        let Some(core) = self.core.get() else {
            return;
        };
        let call = core.call.take();
        let Some(call) = call else {
            return;
        };
        // The write is busy while the functions of `on_cancel` run.
        call.end(&core.driver, false);
        core.busy.set(false);
        if core.alive.get() {
            self.state.set_running(false);
        }
    }
}

impl<I: 'static, T: 'static, E: 'static> WriteCore<I, T, E> {
    fn finish(&self, driver: &Driver, input: &I, answer: Option<Result<T, E>>) {
        let call = self.call.take();
        let Some(call) = call else {
            return;
        };
        call.end(driver, answer.is_some());
        self.busy.set(false);
        if !self.alive.get() {
            return;
        }
        let result = result_of(answer);
        batch(|| {
            // First the state: `on_done` can end the scope, and its signals.
            self.state.set_running(false);
            tell(&self.done, input, &result);
            // `on_done` can also start the next run, whose state is newer.
            if self.alive.get() && !self.busy.get() {
                match result {
                    Ok(value) => self.state.value.1.set(Some(value)),
                    Err(error) => self.state.set_error(Some(error)),
                }
            }
        });
    }
}

struct WriteEachCore<K, I, T, E> {
    driver: Driver,
    key: Box<dyn Fn(&I) -> K>,
    send: Function<I, T, E>,
    limit: Cell<Duration>,
    /// The keys that are busy, from the start of `run` to the end of the call.
    /// The call is `None` while `send` runs, and while the functions of
    /// `on_cancel` run.
    calls: RefCell<Vec<(K, Option<Call>)>>,
    done: Done<I, T, E>,
    alive: Cell<bool>,
    /// The input of each key that is on its way.
    running: Pair<Vec<(K, I)>>,
}

impl<K: PartialEq, I, T, E> WriteEachCore<K, I, T, E> {
    fn free(&self, key: &K) {
        self.calls.borrow_mut().retain(|(busy, _)| busy != key);
    }

    /// The call of a key, and nothing for a key that is not busy.
    fn take_call(&self, key: &K) -> Option<Call> {
        let mut calls = self.calls.borrow_mut();
        let found = calls.iter_mut().find(|(busy, _)| busy == key);
        found.and_then(|(_, call)| call.take())
    }
}

/// Frees a key when `send` panics.
struct StartingKey<'a, K: PartialEq, I, T, E> {
    core: &'a WriteEachCore<K, I, T, E>,
    key: &'a K,
    started: bool,
}

impl<K: PartialEq, I, T, E> Drop for StartingKey<'_, K, I, T, E> {
    fn drop(&mut self) {
        if !self.started {
            self.core.free(self.key);
        }
    }
}

/// One write for many things, each with a key: several things run at a time,
/// and each key runs once at a time. It is `Copy`, as a signal is.
///
/// It has `on_done`, `time_limit`, `cancel(&key)` and `running(&key)`. It has
/// no signals `value` and `error`, because there is no single last result:
/// `on_done` gets each one with its input. It has no `retry`, no `reload`, no
/// `gather`, so no setting makes Weave send a write again.
///
/// Make it in the island or in the slot of a session, not in an item: when a
/// filter takes the card away, the write goes on and `on_done` still gets the
/// result.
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
pub struct WriteEach<K, I, T, E> {
    core: Handle<WriteEachCore<K, I, T, E>>,
    running: ReadSignal<Vec<(K, I)>>,
}

impl<K, I, T, E> Clone for WriteEach<K, I, T, E> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<K, I, T, E> Copy for WriteEach<K, I, T, E> {}

/// Makes a write for each key. `key` says which thing an input is about. The
/// rest is as for [`write`], for each key.
///
/// ```
/// use weave_async::write_each;
///
/// let decide = write_each(
///     |(task, _action): &(u32, &str)| *task,
///     |_decision, _cancel| async { Ok::<(), ()>(()) },
/// );
/// // Without a clock, as on a server, nothing runs.
/// assert!(!decide.run((7, "approve")));
/// assert_eq!(decide.running(&7), None);
/// ```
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
    let running = weave_reactive::signal(Vec::new());
    let handle = Handle::new();
    // Without a driver nothing is kept: a server has no use for the handle.
    if let Some(driver) = Driver::current() {
        let core = Rc::new(WriteEachCore {
            driver: driver.clone(),
            key: Box::new(key),
            send: function(send),
            limit: Cell::new(LIMIT),
            calls: RefCell::default(),
            done: RefCell::new(None),
            alive: Cell::new(true),
            running,
        });
        handle.keep(&driver, &core, |core| end(&core.alive, &core.done));
    }
    WriteEach {
        core: handle,
        running: running.0,
    }
}

impl<K, I, T, E> WriteEach<K, I, T, E>
where
    K: Clone + PartialEq + 'static,
    I: Clone + 'static,
    T: 'static,
    E: 'static,
{
    /// The time that each call has, from the start of `send`. It is 60 seconds
    /// without this, and `Duration::MAX` is no limit. A run that goes on keeps
    /// its limit.
    pub fn time_limit(self, limit: Duration) -> Self {
        if let Some(core) = self.core.get() {
            core.limit.set(limit);
        }
        self
    }

    /// Runs `f` one time for each result, also for a time limit, in the batch
    /// that frees the key. `f` gets the input, so that it knows which thing it
    /// was. It can call [`run`](WriteEach::run) again, also for the same key.
    ///
    /// `f` does not run after the end of the scope or after
    /// [`cancel`](WriteEach::cancel).
    pub fn on_done(self, f: impl FnMut(&I, &Result<T, Failure<E>>) + 'static) -> Self {
        if let Some(core) = self.core.get() {
            let old = core.done.replace(Some(Rc::new(RefCell::new(f))));
            drop(old);
        }
        self
    }

    /// The input that is on its way for `key`, so that a card can show which
    /// action runs. It is tracked. All keys share one signal, so each start and
    /// end runs the readers of all keys again: a `memo` around it stops what
    /// follows.
    #[must_use]
    pub fn running(self, key: &K) -> Option<I> {
        self.running.with(|running| {
            let found = running.iter().find(|(busy, _)| busy == key);
            found.map(|(_, input)| input.clone())
        })
    }

    /// Sends `input` now. It gives `false`, and sends nothing, while the last
    /// run of the same key goes on, after the end of the scope and without a
    /// driver.
    pub fn run(self, input: I) -> bool {
        let Some(core) = self.core.get() else {
            return false;
        };
        let key = untrack(|| (core.key)(&input));
        if core.calls.borrow().iter().any(|(busy, _)| *busy == key) {
            return false;
        }
        core.calls.borrow_mut().push((key.clone(), None));
        // `send` is code of the app: a panic there must free the key.
        let mut starting = StartingKey {
            core: &core,
            key: &key,
            started: false,
        };
        let (finished, its_key, sent) = (Rc::clone(&core), key.clone(), input.clone());
        let call = Call::start_now(
            &core.driver,
            core.limit.get(),
            |cancel| (core.send)(input.clone(), cancel),
            move |driver, answer| finished.finish(driver, &its_key, &sent, answer),
        );
        starting.started = true;
        drop(starting);
        if let Some((_, place)) = core
            .calls
            .borrow_mut()
            .iter_mut()
            .find(|(busy, _)| *busy == key)
        {
            *place = Some(call);
        }
        // `send` can have ended the scope.
        if core.alive.get() {
            core.running.1.update(|running| running.push((key, input)));
        }
        true
    }

    /// Stops the call of `key`, as a time limit does. `running(&key)` is then
    /// `None`, `on_done` does not run for it, and the key is free. Other keys
    /// go on. The server can still have done it. It does nothing for a key
    /// that does not run, and after the end of the scope.
    pub fn cancel(self, key: &K) {
        let Some(core) = self.core.get() else {
            return;
        };
        let call = core.take_call(key);
        let Some(call) = call else {
            return;
        };
        // The key is busy while the functions of `on_cancel` run.
        call.end(&core.driver, false);
        core.free(key);
        if core.alive.get() {
            core.running
                .1
                .update(|running| running.retain(|(busy, _)| busy != key));
        }
    }
}

impl<K, I, T, E> WriteEachCore<K, I, T, E>
where
    K: PartialEq + 'static,
    I: 'static,
    T: 'static,
    E: 'static,
{
    fn finish(&self, driver: &Driver, key: &K, input: &I, answer: Option<Result<T, E>>) {
        let call = self.take_call(key);
        let Some(call) = call else {
            return;
        };
        call.end(driver, answer.is_some());
        self.free(key);
        if !self.alive.get() {
            return;
        }
        let result = result_of(answer);
        batch(|| {
            self.running
                .1
                .update(|running| running.retain(|(busy, _)| busy != key));
            tell(&self.done, input, &result);
        });
    }
}
