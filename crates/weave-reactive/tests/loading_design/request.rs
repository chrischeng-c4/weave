//! A load, a write, their state, and the cancel signal.

use std::cell::{Cell, RefCell};
use std::future::Future;
use std::rc::Rc;
use std::time::Duration;

use weave_reactive::{ReadSignal, WriteSignal, batch, effect, signal, untrack};

use super::driver::{Driver, Handle, LocalFuture, TimerKey, current};

/// Says to the function of the app that nobody waits for its answer.
#[derive(Clone, Default)]
pub struct Cancel(Rc<CancelInner>);

#[derive(Default)]
struct CancelInner {
    cancelled: Cell<bool>,
    hooks: RefCell<Vec<Box<dyn FnOnce()>>>,
}

impl Cancel {
    pub fn is_cancelled(&self) -> bool {
        self.0.cancelled.get()
    }

    /// Runs `f` at the cancel, or now when it was cancelled before.
    pub fn on_cancel(&self, f: impl FnOnce() + 'static) {
        if self.is_cancelled() {
            f();
        } else {
            self.0.hooks.borrow_mut().push(Box::new(f));
        }
    }

    fn cancel(&self) {
        self.0.cancelled.set(true);
        let hooks = self.0.hooks.take();
        hooks.into_iter().for_each(|hook| hook());
    }
}

/// Why there is no answer.
#[derive(Clone, Debug, PartialEq)]
pub enum Failure<E> {
    /// The time limit passed. For a write, the server can still have done it.
    TimedOut,
    /// The error of the function.
    Failed(E),
}

/// Three facts that do not depend on each other. Each has its own signal, and
/// all are written in one batch.
pub struct State<T, E> {
    value: Pair<Option<T>>,
    error: Pair<Option<Failure<E>>>,
    running: Pair<bool>,
}

type Pair<T> = (ReadSignal<T>, WriteSignal<T>);

impl<T, E> Clone for State<T, E> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T, E> Copy for State<T, E> {}

impl<T: PartialEq + 'static, E: 'static> State<T, E> {
    fn new() -> Self {
        Self {
            value: signal(None),
            error: signal(None),
            running: signal(false),
        }
    }

    fn set_running(self, running: bool) {
        if self.running.0.get_untracked() != running {
            self.running.1.set(running);
        }
    }

    fn set_value(self, value: Option<T>) {
        if self.value.0.with_untracked(|old| *old != value) {
            self.value.1.set(value);
        }
    }

    fn set_error(self, error: Option<Failure<E>>) {
        if error.is_some() || self.error.0.with_untracked(Option::is_some) {
            self.error.1.set(error);
        }
    }
}

/// One call of the function of the app, with its time limit.
struct Call {
    task: u64,
    limit: TimerKey,
    cancel: Cancel,
}

impl Call {
    fn start<R: 'static>(
        driver: &Rc<Driver>,
        limit: Duration,
        future: impl FnOnce(Cancel) -> LocalFuture<R>,
        done: impl Fn(Option<R>) + 'static,
    ) -> Self {
        let cancel = Cancel::default();
        let future = future(cancel.clone());
        let done = Rc::new(done);
        let answered = Rc::clone(&done);
        let task = driver.spawn(async move { answered(Some(future.await)) });
        Self {
            task,
            limit: driver.at(limit, move || done(None)),
            cancel,
        }
    }

    /// The call is over: with an answer, or because nobody waits for it.
    fn end(self, driver: &Driver, answered: bool) {
        driver.remove(self.limit);
        if !answered {
            self.cancel.cancel();
        }
        driver.cancel(self.task);
    }
}

type Function<I, T, E> = Box<dyn Fn(I, Cancel) -> LocalFuture<Result<T, E>>>;

enum Phase {
    Idle,
    /// A request is due.
    Due(TimerKey),
    /// `again`: a trigger came after the start.
    Running {
        call: Call,
        again: bool,
    },
}

pub struct LoadCore<K, T, E> {
    driver: Option<Rc<Driver>>,
    fetch: Function<K, T, E>,
    limit: Cell<Duration>,
    gather: Cell<Duration>,
    key: RefCell<Option<K>>,
    phase: RefCell<Phase>,
    state: State<T, E>,
}

/// The handle of a load. The signals are the state, for the reader.
pub struct Load<K, T, E> {
    core: Handle<LoadCore<K, T, E>>,
    state: State<T, E>,
}

impl<K, T, E> Clone for Load<K, T, E> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<K, T, E> Copy for Load<K, T, E> {}

/// Loads the value of `key`. Another key ends the request of the old one and
/// forgets its value. `None` is nothing to load.
pub fn load<K, T, E, F>(
    key: impl Fn() -> Option<K> + 'static,
    fetch: impl Fn(K, Cancel) -> F + 'static,
) -> Load<K, T, E>
where
    K: Clone + PartialEq + 'static,
    T: PartialEq + 'static,
    E: 'static,
    F: Future<Output = Result<T, E>> + 'static,
{
    let core = Rc::new(LoadCore {
        driver: current(),
        fetch: Box::new(move |key, cancel| Box::pin(fetch(key, cancel))),
        limit: Cell::new(Duration::from_secs(30)),
        gather: Cell::new(Duration::ZERO),
        key: RefCell::new(None),
        phase: RefCell::new(Phase::Idle),
        state: State::new(),
    });
    let state = core.state;
    let watched = Rc::clone(&core);
    let handle = Handle::new(core, |core| core.stop());
    effect(move || {
        let key = key();
        untrack(|| watched.change_key(key));
    });
    Load {
        core: handle,
        state,
    }
}

impl<K, T, E> LoadCore<K, T, E>
where
    K: Clone + PartialEq + 'static,
    T: PartialEq + 'static,
    E: 'static,
{
    fn change_key(self: &Rc<Self>, key: Option<K>) {
        if *self.key.borrow() == key {
            return;
        }
        let some = key.is_some();
        let old = self.key.replace(key);
        drop(old);
        self.stop();
        batch(|| {
            self.state.set_value(None);
            self.state.set_error(None);
            // Also without a driver: the server shows a load that will run.
            self.state.set_running(some);
        });
        if some {
            self.schedule(Duration::ZERO);
        }
    }

    /// Never at once: an island can be hydrating now.
    fn schedule(self: &Rc<Self>, after: Duration) {
        if let Some(driver) = &self.driver {
            let core = Rc::clone(self);
            let key = driver.at(after, move || core.start());
            self.phase.replace(Phase::Due(key));
        }
    }

    fn start(self: &Rc<Self>) {
        let key = self.key.borrow().clone();
        let (Some(driver), Some(key)) = (&self.driver, key) else {
            return;
        };
        let core = Rc::clone(self);
        let call = Call::start(
            driver,
            self.limit.get(),
            |cancel| (self.fetch)(key, cancel),
            move |answer| core.finish(answer),
        );
        self.phase.replace(Phase::Running { call, again: false });
    }

    fn stop(&self) {
        let phase = self.phase.replace(Phase::Idle);
        let Some(driver) = &self.driver else {
            return;
        };
        match phase {
            Phase::Idle => {}
            Phase::Due(timer) => driver.remove(timer),
            Phase::Running { call, .. } => call.end(driver, false),
        }
    }

    fn finish(self: &Rc<Self>, answer: Option<Result<T, E>>) {
        let Some(driver) = &self.driver else {
            return;
        };
        let Phase::Running { call, again } = self.phase.replace(Phase::Idle) else {
            return;
        };
        call.end(driver, answer.is_some());
        if again {
            self.schedule(self.gather.get());
        }
        batch(|| {
            match answer {
                Some(Ok(value)) => {
                    self.state.set_value(Some(value));
                    self.state.set_error(None);
                }
                Some(Err(error)) => self.state.set_error(Some(Failure::Failed(error))),
                None => self.state.set_error(Some(Failure::TimedOut)),
            }
            self.state.set_running(again);
        });
    }

    fn reload(self: &Rc<Self>) {
        if self.key.borrow().is_none() || self.driver.is_none() {
            return;
        }
        let idle = match &mut *self.phase.borrow_mut() {
            Phase::Idle => true,
            Phase::Due(_) => false,
            Phase::Running { again, .. } => {
                *again = true;
                false
            }
        };
        if idle {
            self.schedule(self.gather.get());
            self.state.set_running(true);
        }
    }
}

impl<K, T, E> Load<K, T, E>
where
    K: Clone + PartialEq + 'static,
    T: PartialEq + 'static,
    E: 'static,
{
    pub fn time_limit(self, limit: Duration) -> Self {
        if let Some(core) = self.core.get() {
            core.limit.set(limit);
        }
        self
    }

    /// A reload waits this long, so that more triggers join it.
    pub fn gather(self, window: Duration) -> Self {
        if let Some(core) = self.core.get() {
            core.gather.set(window);
        }
        self
    }

    pub fn value(self) -> ReadSignal<Option<T>> {
        self.state.value.0
    }

    pub fn error(self) -> ReadSignal<Option<Failure<E>>> {
        self.state.error.0
    }

    pub fn running(self) -> ReadSignal<bool> {
        self.state.running.0
    }

    /// Asks for a request that starts after this call.
    pub fn reload(self) {
        if let Some(core) = self.core.get() {
            core.reload();
        }
    }

    /// Changes the value here, for example with the answer of a write. A
    /// request that is on its way does not know the change: it starts again.
    pub fn edit(self, f: impl FnOnce(&mut T)) {
        let Some(core) = self.core.get() else {
            return;
        };
        if matches!(&*core.phase.borrow(), Phase::Running { .. }) {
            core.stop();
            core.schedule(Duration::ZERO);
        }
        if self.state.value.0.with_untracked(Option::is_some) {
            self.state.value.1.update(|value| {
                if let Some(value) = value {
                    f(value);
                }
            });
        }
    }
}

type Done<T, E> = RefCell<Option<Box<dyn FnMut(&Result<T, Failure<E>>)>>>;

pub struct WriteCore<I, T, E> {
    driver: Option<Rc<Driver>>,
    send: Function<I, T, E>,
    limit: Cell<Duration>,
    call: RefCell<Option<Call>>,
    done: Done<T, E>,
    /// The scope is there, and with it the signals.
    alive: Cell<bool>,
    state: State<T, E>,
}

/// The handle of a write. It has no `retry`, no `reload` and no key.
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

/// `send` runs one time for each [`Write::run`] that returns true.
pub fn write<I, T, E, F>(send: impl Fn(I, Cancel) -> F + 'static) -> Write<I, T, E>
where
    I: 'static,
    T: PartialEq + 'static,
    E: 'static,
    F: Future<Output = Result<T, E>> + 'static,
{
    let core = Rc::new(WriteCore {
        driver: current(),
        send: Box::new(move |input, cancel| Box::pin(send(input, cancel))),
        limit: Cell::new(Duration::from_secs(60)),
        call: RefCell::new(None),
        done: RefCell::new(None),
        alive: Cell::new(true),
        state: State::new(),
    });
    let state = core.state;
    // The request goes on: to stop it here would not undo it on the server.
    let handle = Handle::new(core, |core| {
        core.alive.set(false);
        let done = core.done.take();
        drop(done);
    });
    Write {
        core: handle,
        state,
    }
}

impl<I: 'static, T: PartialEq + 'static, E: 'static> Write<I, T, E> {
    pub fn on_done(self, f: impl FnMut(&Result<T, Failure<E>>) + 'static) -> Self {
        if let Some(core) = self.core.get() {
            core.done.replace(Some(Box::new(f)));
        }
        self
    }

    pub fn error(self) -> ReadSignal<Option<Failure<E>>> {
        self.state.error.0
    }

    pub fn running(self) -> ReadSignal<bool> {
        self.state.running.0
    }

    /// `false`, and no request, while the last one runs.
    pub fn run(self, input: I) -> bool {
        let Some(core) = self.core.get() else {
            return false;
        };
        let Some(driver) = &core.driver else {
            return false;
        };
        if core.call.borrow().is_some() {
            return false;
        }
        let finished = Rc::clone(&core);
        let call = Call::start(
            driver,
            core.limit.get(),
            |cancel| (core.send)(input, cancel),
            move |answer| finished.finish(answer),
        );
        core.call.replace(Some(call));
        batch(|| {
            self.state.set_value(None);
            self.state.set_error(None);
            self.state.set_running(true);
        });
        true
    }
}

impl<I: 'static, T: PartialEq + 'static, E: 'static> WriteCore<I, T, E> {
    fn finish(&self, answer: Option<Result<T, E>>) {
        let call = self.call.take();
        if let (Some(call), Some(driver)) = (call, &self.driver) {
            call.end(driver, answer.is_some());
        }
        if !self.alive.get() {
            return;
        }
        let result = match answer {
            Some(answer) => answer.map_err(Failure::Failed),
            None => Err(Failure::TimedOut),
        };
        batch(|| {
            // First the state: `done` can end the scope, and its signals.
            self.state.set_running(false);
            let done = self.done.take();
            if let Some(mut done) = done {
                done(&result);
                if self.alive.get() {
                    self.done.replace(Some(done));
                }
            }
            if self.alive.get() {
                match result {
                    Ok(value) => self.state.set_value(Some(value)),
                    Err(error) => self.state.set_error(Some(error)),
                }
            }
        });
    }
}
