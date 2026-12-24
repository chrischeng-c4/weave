//! `write`: a change that is sent one time.

use std::future::Future;
use std::time::Duration;

use weave_reactive::{ReadSignal, signal};

use crate::cancel::{Cancel, Failure, Progress};
use crate::handle::Handle;
use crate::runs::{Runs, Shown};
use crate::state::{Pair, State};

/// Writes nothing when the value is equal.
fn set_progress((read, write): Pair<Option<Progress>>, progress: Option<Progress>) {
    if read.get_untracked() != progress {
        write.set(progress);
    }
}

/// The facts about the last run, and how far the one is that is on its way.
struct Facts<T, E> {
    state: State<T, E>,
    progress: Pair<Option<Progress>>,
}

impl<T, E> Clone for Facts<T, E> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T, E> Copy for Facts<T, E> {}

impl<I: 'static, T: 'static, E: 'static> Shown<(), I, T, E> for Facts<T, E> {
    fn started(&self, (): (), _: I) {
        let old = (self.state.clear_value(), self.state.set_error(None));
        self.state.set_running(true);
        drop(old);
    }

    fn progressed(&self, _: u64, progress: Progress) {
        set_progress(self.progress, Some(progress));
    }

    fn ended(&self, (): &(), _: u64) {
        self.state.set_running(false);
        set_progress(self.progress, None);
    }

    fn cancelled(&self, (): &(), _: u64) {
        // A function can cancel its own run, which cleared nothing yet.
        let old = (self.state.clear_value(), self.state.set_error(None));
        self.state.set_running(false);
        set_progress(self.progress, None);
        drop(old);
    }

    fn finished(&self, result: Result<T, Failure<E>>) {
        match result {
            Ok(value) => self.state.value.1.set(Some(value)),
            Err(failure) => drop(self.state.set_error(Some(failure))),
        }
    }
}

/// The runs of a write, which has one key.
type One<I, T, E> = Runs<(), I, T, E, Facts<T, E>>;

/// A change that is sent one time, which [`write()`] makes. It is `Copy`, as a
/// signal is.
///
/// After the end of its scope, [`run`](Write::run) and
/// [`cancel`](Write::cancel) do nothing, and a read of its signals panics, as
/// for each signal.
///
/// Weave never sends a write again by itself, so there is no `retry`:
///
/// ```
/// use std::time::Duration;
/// use weave_async::write;
/// let save = write(|input: u32, _| async move { Ok::<u32, ()>(input) });
/// save.time_limit(Duration::from_secs(5));
/// ```
///
/// ```compile_fail,E0599
/// use std::time::Duration;
/// use weave_async::write;
/// let save = write(|input: u32, _| async move { Ok::<u32, ()>(input) });
/// save.retry(|_, _| Some(Duration::from_secs(5)));
/// ```
pub struct Write<I, T, E> {
    runs: Handle<One<I, T, E>>,
    facts: Facts<T, E>,
}

impl<I, T, E> Clone for Write<I, T, E> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<I, T, E> Copy for Write<I, T, E> {}

/// Sends a change with `send`, one time for each [`Write::run`] that gives
/// `true`. For several things at a time there is
/// [`write_each`](crate::write_each).
///
/// The end of the scope does not cancel a call: to stop it does not undo what
/// the server did. It goes on to its answer or its time limit, and nobody is
/// told. So `send` takes what it needs from its input, and must not read a
/// signal of its scope after an `await`. Where the answer matters after a
/// dialog closes, make the write in the island and not in the dialog.
///
/// Without a driver, as on a server, `send` is never called.
pub fn write<I, T, E, F>(send: impl Fn(I, Cancel) -> F + 'static) -> Write<I, T, E>
where
    I: Clone + 'static,
    T: 'static,
    E: 'static,
    F: Future<Output = Result<T, E>> + 'static,
{
    let facts = Facts {
        state: State::new(),
        progress: signal(None),
    };
    Write {
        runs: Runs::make(|_| (), send, facts),
        facts,
    }
}

impl<I: Clone + 'static, T: 'static, E: 'static> Write<I, T, E> {
    /// The time that each call has, from its start. It is 60 seconds without
    /// this, and `Duration::MAX` is no limit. After it the state is
    /// [`Failure::TimedOut`], but the server can still have done the change:
    /// load again to see. A call whose future panicked ends at the limit too:
    /// without a limit, it ends only with [`cancel`](Write::cancel).
    pub fn time_limit(self, limit: Duration) -> Self {
        if let Some(runs) = self.runs.get() {
            runs.set_limit(limit);
        }
        self
    }

    /// Runs `f` one time for each result, also for a time limit, with the
    /// input. It can reload a list, end its own scope and call
    /// [`run`](Write::run): the state is then that of the newer run. `value`
    /// and `error` get the result after `f`, in the same batch. `f` does not
    /// run after a [`cancel`](Write::cancel) or the end of the scope. A second
    /// `on_done` takes the place of the first.
    pub fn on_done(self, f: impl FnMut(&I, &Result<T, Failure<E>>) + 'static) -> Self {
        if let Some(runs) = self.runs.get() {
            runs.set_done(f);
        }
        self
    }

    /// The answer of the last run. The next one clears it.
    #[must_use]
    pub fn value(self) -> ReadSignal<Option<T>> {
        self.facts.state.value.0
    }

    /// Why the last run failed. The next one clears it.
    #[must_use]
    pub fn error(self) -> ReadSignal<Option<Failure<E>>> {
        self.facts.state.error.0
    }

    /// Whether a call is on its way.
    #[must_use]
    pub fn running(self) -> ReadSignal<bool> {
        self.facts.state.running.0
    }

    /// How much of the upload was sent, while the call is on its way. It is
    /// `None` before the first report and after the end of the call. The
    /// function of the write reports it with [`Cancel::report_progress`].
    #[must_use]
    pub fn progress(self) -> ReadSignal<Option<Progress>> {
        self.facts.progress.0
    }

    /// Sends `input` now. `false`, and nothing is sent, while the last run is
    /// not over (a double click), after the end of the scope and on a server.
    pub fn run(self, input: I) -> bool {
        self.runs.get().is_some_and(|runs| runs.run(input))
    }

    /// Stops the call. There is no result, and `on_done` does not run. The
    /// server can still have done the change. Without a call this does
    /// nothing.
    pub fn cancel(self) {
        if let Some(runs) = self.runs.get() {
            runs.cancel(&());
        }
    }
}
