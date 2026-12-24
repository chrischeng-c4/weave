//! `write_each`: a write for many things at a time.

use std::future::Future;
use std::time::Duration;

use weave_reactive::{ReadSignal, signal};

use crate::cancel::{Cancel, Failure, Progress};
use crate::handle::Handle;
use crate::runs::{Runs, Shown};
use crate::state::Pair;

/// The numbers of the runs that reported, with the last report. It does not
/// depend on the types of a write, so an app has its code one time.
type Reports = Pair<Vec<(u64, Progress)>>;

fn find(all: &[(u64, Progress)], number: u64) -> Option<Progress> {
    let found = all.iter().find(|(run, _)| *run == number);
    found.map(|(_, progress)| *progress)
}

/// `None` forgets the run. Writes nothing when the value is equal.
fn set_progress((read, write): Reports, number: u64, progress: Option<Progress>) {
    if read.with_untracked(|all| find(all, number)) != progress {
        write.update(|all| {
            all.retain(|(run, _)| *run != number);
            all.extend(progress.map(|progress| (number, progress)));
        });
    }
}

/// The inputs that are on their way, with their keys, and how far they are.
/// All keys share the two signals.
struct Sent<K, I> {
    inputs: Pair<Vec<(K, I)>>,
    progress: Reports,
}

impl<K: PartialEq + 'static, I: 'static, T, E> Shown<K, I, T, E> for Sent<K, I> {
    fn started(&self, key: K, input: I) {
        self.inputs.1.update(|sent| sent.push((key, input)));
    }

    fn progressed(&self, number: u64, progress: Progress) {
        set_progress(self.progress, number, Some(progress));
    }

    fn ended(&self, key: &K, number: u64) {
        set_progress(self.progress, number, None);
        let place = |sent: &Vec<(K, I)>| sent.iter().position(|(busy, _)| busy == key);
        // A run that its own function cancelled is not in the list.
        if let Some(at) = self.inputs.0.with_untracked(place) {
            let mut old = None;
            self.inputs.1.update(|sent| old = Some(sent.remove(at)));
            // The drop of an input is code of the app: it runs after the
            // borrow, and last, because it can end the scope of the signals.
            drop(old);
        }
    }
}

type Many<K, I, T, E> = Runs<K, I, T, E, Sent<K, I>>;

/// A write for many things, which [`write_each`] makes. It is `Copy`, as a
/// signal is.
///
/// It has no signals `value` and `error`, because there is no single last
/// result: [`on_done`](WriteEach::on_done) gets each one with its input. After
/// the end of its scope, [`run`](WriteEach::run) and
/// [`cancel`](WriteEach::cancel) do nothing, and
/// [`running`](WriteEach::running) and [`progress`](WriteEach::progress)
/// panic, as a read of each signal.
///
/// Weave never sends a write again by itself, so there is no `retry`:
///
/// ```
/// use std::time::Duration;
/// use weave_async::write_each;
/// let save = write_each(|id: &u32| *id, |id, _| async move { Ok::<u32, ()>(id) });
/// save.time_limit(Duration::from_secs(5));
/// ```
///
/// ```compile_fail,E0599
/// use std::time::Duration;
/// use weave_async::write_each;
/// let save = write_each(|id: &u32| *id, |id, _| async move { Ok::<u32, ()>(id) });
/// save.retry(|_, _| Some(Duration::from_secs(5)));
/// ```
pub struct WriteEach<K, I, T, E> {
    runs: Handle<Many<K, I, T, E>>,
    sent: ReadSignal<Vec<(K, I)>>,
    progress: ReadSignal<Vec<(u64, Progress)>>,
}

impl<K, I, T, E> Clone for WriteEach<K, I, T, E> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<K, I, T, E> Copy for WriteEach<K, I, T, E> {}

/// Like [`write`](crate::write), for many things at a time. `key` gives the
/// thing that an input is about. One key runs once at a time, and different
/// keys run together.
///
/// Make it in the island and not in the item of a list. When a filter takes
/// the item away, the call goes on and
/// [`on_done`](WriteEach::on_done) still gets the result.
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
    let (inputs, progress) = (signal(Vec::new()), signal(Vec::new()));
    WriteEach {
        runs: Runs::make(key, send, Sent { inputs, progress }),
        sent: inputs.0,
        progress: progress.0,
    }
}

impl<K, I, T, E> WriteEach<K, I, T, E>
where
    K: Clone + PartialEq + 'static,
    I: Clone + 'static,
    T: 'static,
    E: 'static,
{
    /// The time that each call has, from its start. It is 60 seconds without
    /// this, and `Duration::MAX` is no limit. After it the result is
    /// [`Failure::TimedOut`], but the server can still have done the change:
    /// load again to see. A call whose future panicked ends at the limit too:
    /// without a limit, it ends only with [`cancel`](WriteEach::cancel).
    pub fn time_limit(self, limit: Duration) -> Self {
        if let Some(runs) = self.runs.get() {
            runs.set_limit(limit);
        }
        self
    }

    /// Runs `f` one time for each result, also for a time limit, with the
    /// input. It can end its own scope and call [`run`](WriteEach::run). `f`
    /// does not run after a [`cancel`](WriteEach::cancel) or the end of the
    /// scope. A second `on_done` takes the place of the first.
    pub fn on_done(self, f: impl FnMut(&I, &Result<T, Failure<E>>) + 'static) -> Self {
        if let Some(runs) = self.runs.get() {
            runs.set_done(f);
        }
        self
    }

    /// The input that is on its way for `key`. The running effect subscribes,
    /// and runs again at the start and the end of each key: a `memo` around
    /// this stops what follows.
    #[must_use]
    pub fn running(self, key: &K) -> Option<I> {
        self.sent.with(|sent| {
            let found = sent.iter().find(|(busy, _)| busy == key);
            found.map(|(_, input)| input.clone())
        })
    }

    /// How much of the upload of `key` was sent, while its call is on its way.
    /// It is `None` before the first report and after the end of the call. The
    /// function of the write reports it with [`Cancel::report_progress`]. The
    /// running effect subscribes, and runs again at the reports of each key: a
    /// `memo` around this stops what follows.
    #[must_use]
    pub fn progress(self, key: &K) -> Option<Progress> {
        let number = self.runs.get().and_then(|runs| runs.number(key));
        self.progress
            .with(|all| number.and_then(|number| find(all, number)))
    }

    /// Sends `input` now. `false`, and nothing is sent, while the last run of
    /// the same key is not over, after the end of the scope and on a server.
    pub fn run(self, input: I) -> bool {
        self.runs.get().is_some_and(|runs| runs.run(input))
    }

    /// Stops the call of `key` and no other. There is no result, and `on_done`
    /// does not run. The server can still have done the change. Without a call
    /// of this key it does nothing.
    pub fn cancel(self, key: &K) {
        if let Some(runs) = self.runs.get() {
            runs.cancel(key);
        }
    }
}
