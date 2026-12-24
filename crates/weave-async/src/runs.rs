//! The runs of a write, one at a time for each key. A `write` has one key.

use std::cell::{Cell, RefCell};
use std::future::Future;
use std::rc::Rc;
use std::time::Duration;

use crate::call::{Answer, Call};
use crate::cancel::{Cancel, Failure, Progress};
use crate::driver::Driver;
use crate::handle::Handle;

/// The time limit of a write that has no other.
const LIMIT: Duration = Duration::from_secs(60);

type Send<I, T, E> = Box<dyn Fn(I, Cancel) -> Answer<Result<T, E>>>;

type OnDone<I, T, E> = Rc<RefCell<dyn FnMut(&I, &Result<T, Failure<E>>)>>;

/// What a reader sees of the runs. All calls come in a batch, while the scope
/// of the signals is there.
pub(crate) trait Shown<K, I, T, E>: 'static {
    fn started(&self, key: K, input: I);
    /// The run with this number is on its way and sent more.
    fn progressed(&self, number: u64, progress: Progress);
    /// The run is over, and its result can follow.
    fn ended(&self, key: &K, number: u64);
    /// The run is over without a result.
    fn cancelled(&self, key: &K, number: u64) {
        self.ended(key, number);
    }
    /// The result, unless `on_done` started a newer run.
    fn finished(&self, _: Result<T, Failure<E>>) {}
}

enum Phase {
    /// `send` runs now.
    Starting(Cancel),
    Running(Call),
    /// The functions of `on_cancel` run now.
    Ending,
}

struct Run<K> {
    key: K,
    number: u64,
    phase: Phase,
    /// A report of `send` itself, which waits for the start.
    early: Option<Progress>,
}

pub(crate) struct Runs<K, I, T, E, S> {
    driver: Driver,
    key: Box<dyn Fn(&I) -> K>,
    send: Send<I, T, E>,
    limit: Cell<Duration>,
    /// The keys that are busy, from the start of `send` to the end of the call.
    busy: RefCell<Vec<Run<K>>>,
    /// The number of the last run.
    last: Cell<u64>,
    /// A run started or was cancelled since the last result: the state is that
    /// of this run.
    newer: Cell<bool>,
    done: RefCell<Option<OnDone<I, T, E>>>,
    /// The scope is there, and with it the signals.
    alive: Cell<bool>,
    shown: S,
}

/// Frees a key at the end of a run, also by a panic of the app.
struct Free<'a, K, I, T, E, S>(&'a Runs<K, I, T, E, S>, u64);

impl<K, I, T, E, S> Drop for Free<'_, K, I, T, E, S> {
    fn drop(&mut self) {
        let old = {
            let mut busy = self.0.busy.borrow_mut();
            let at = busy.iter().position(|run| run.number == self.1);
            at.map(|at| busy.swap_remove(at))
        };
        drop(old);
    }
}

impl<K, I, T, E, S> Runs<K, I, T, E, S>
where
    K: Clone + PartialEq + 'static,
    I: Clone + 'static,
    T: 'static,
    E: 'static,
    S: Shown<K, I, T, E>,
{
    /// Without a driver nothing is kept, and the handle finds nothing.
    pub(crate) fn make<F>(
        key: impl Fn(&I) -> K + 'static,
        send: impl Fn(I, Cancel) -> F + 'static,
        shown: S,
    ) -> Handle<Self>
    where
        F: Future<Output = Result<T, E>> + 'static,
    {
        let handle = Handle::new();
        if let Some(driver) = Driver::current() {
            let runs = Rc::new(Self {
                driver,
                key: Box::new(key),
                send: Box::new(move |input, cancel| Box::pin(send(input, cancel))),
                limit: Cell::new(LIMIT),
                busy: RefCell::default(),
                last: Cell::new(0),
                newer: Cell::new(false),
                done: RefCell::new(None),
                alive: Cell::new(true),
                shown,
            });
            // The calls go on: to stop one does not undo it on the server.
            handle.keep(&runs.driver, &runs, |runs| {
                runs.alive.set(false);
                let done = runs.done.take();
                drop(done);
            });
        }
        handle
    }

    pub(crate) fn set_limit(&self, limit: Duration) {
        self.limit.set(limit);
    }

    pub(crate) fn set_done(&self, f: impl FnMut(&I, &Result<T, Failure<E>>) + 'static) {
        let old = self.done.replace(Some(Rc::new(RefCell::new(f))));
        drop(old);
    }

    /// `false`, and no call, while the last one of the same key is not over.
    pub(crate) fn run(self: &Rc<Self>, input: I) -> bool {
        self.driver.call(|| {
            let key = (self.key)(&input);
            if self.busy.borrow().iter().any(|run| run.key == key) {
                return false;
            }
            self.start(key, input);
            true
        })
    }

    /// The only place that calls `send`.
    fn start(self: &Rc<Self>, key: K, input: I) {
        let number = self.last.get() + 1;
        self.last.set(number);
        let cancel = Cancel::default();
        let run = Run {
            key: key.clone(),
            number,
            phase: Phase::Starting(cancel.clone()),
            early: None,
        };
        // Weak, because the run keeps the signal, and the app can keep it too.
        let runs = Rc::downgrade(self);
        cancel.on_report(move |progress| {
            if let Some(runs) = runs.upgrade() {
                runs.report(number, progress);
            }
        });
        self.busy.borrow_mut().push(run);
        let starting = Free(self, number);
        let future = (self.send)(input.clone(), cancel.clone());
        // `send` cancelled its own run: the future is not polled.
        if cancel.is_cancelled() {
            return;
        }
        let (runs, sent) = (Rc::clone(self), Rc::new((key.clone(), input.clone())));
        let call = Call::start(
            &self.driver,
            self.limit.get(),
            cancel,
            move |_| future,
            move |_, answer| runs.finish(number, &sent.0, &sent.1, answer),
        );
        self.set_phase(number, Phase::Running(call));
        std::mem::forget(starting);
        self.newer.set(true);
        // `send` can have ended the scope.
        if self.alive.get() {
            self.shown.started(key, input);
            let early = {
                let mut busy = self.busy.borrow_mut();
                let run = busy.iter_mut().find(|run| run.number == number);
                run.and_then(|run| run.early.take())
            };
            if let Some(progress) = early {
                self.report(number, progress);
            }
        }
    }

    /// Shows how far a run is. A report for a run that is over finds nothing.
    fn report(&self, number: u64, progress: Progress) {
        if !self.alive.get() {
            return;
        }
        let shows = {
            let mut busy = self.busy.borrow_mut();
            let Some(run) = busy.iter_mut().find(|run| run.number == number) else {
                return;
            };
            if let Phase::Starting(_) = run.phase {
                run.early = Some(progress);
            }
            matches!(run.phase, Phase::Running(_))
        };
        if shows {
            self.driver.call(|| self.shown.progressed(number, progress));
        }
    }

    /// The number of the run of `key` that is not over.
    pub(crate) fn number(&self, key: &K) -> Option<u64> {
        let busy = self.busy.borrow();
        let run = busy.iter().find(|run| run.key == *key);
        run.map(|run| run.number)
    }

    /// Gives the phase before, or `None` when the run is over.
    fn set_phase(&self, number: u64, phase: Phase) -> Option<Phase> {
        let mut busy = self.busy.borrow_mut();
        let run = busy.iter_mut().find(|run| run.number == number)?;
        Some(std::mem::replace(&mut run.phase, phase))
    }

    fn finish(&self, number: u64, key: &K, input: &I, answer: Option<Result<T, E>>) {
        let Some(Phase::Running(call)) = self.set_phase(number, Phase::Ending) else {
            return;
        };
        let ending = Free(self, number);
        if self.alive.get() {
            self.shown.ended(key, number);
        }
        call.end(&self.driver, answer.is_some());
        drop(ending);
        let result = match answer {
            Some(answer) => answer.map_err(Failure::Failed),
            None => Err(Failure::TimedOut),
        };
        // `on_done` can end the scope, start the next run or panic: no borrow
        // of its place is held, and the state still gets the result.
        self.newer.set(false);
        let done = self.done.borrow().clone();
        if let Some(done) = done {
            self.driver.hold(|| (done.borrow_mut())(input, &result));
        }
        if self.alive.get() && !self.newer.get() {
            self.shown.finished(result);
        }
    }

    pub(crate) fn cancel(&self, key: &K) {
        self.driver.call(|| {
            let found = {
                let mut busy = self.busy.borrow_mut();
                busy.iter_mut().find(|run| run.key == *key).map(|run| {
                    let phase = std::mem::replace(&mut run.phase, Phase::Ending);
                    (run.number, phase)
                })
            };
            match found {
                Some((number, Phase::Starting(signal))) => {
                    self.stop(number, key, || signal.cancel(&self.driver));
                }
                Some((number, Phase::Running(call))) => {
                    self.stop(number, key, || call.end(&self.driver, false));
                }
                Some((_, Phase::Ending)) | None => {}
            }
        });
    }

    /// Only a handle calls this, so the scope is there. `end` runs code of the
    /// app.
    fn stop(&self, number: u64, key: &K, end: impl FnOnce()) {
        let _ending = Free(self, number);
        self.newer.set(true);
        self.shown.cancelled(key, number);
        end();
    }
}
