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
    /// There is an answer: the signal does nothing any more.
    answered: Cell<bool>,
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
        } else if !self.0.answered.get() {
            self.0.hooks.borrow_mut().push(Box::new(f));
        }
    }

    fn cancel(&self) {
        self.0.cancelled.set(true);
        let hooks = self.0.hooks.take();
        hooks.into_iter().for_each(|hook| hook());
    }

    fn answered(&self) {
        self.0.answered.set(true);
        let hooks = self.0.hooks.take();
        drop(hooks);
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

impl<T: 'static, E: 'static> State<T, E> {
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

    fn set_value(self, value: Option<T>)
    where
        T: PartialEq,
    {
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
        if answered {
            self.cancel.answered();
        } else {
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
    /// Goes up with each stop: another key, an edit, the end of the scope.
    /// Code of the app runs at the end of a call and can cause one.
    stops: Cell<u64>,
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
        stops: Cell::new(0),
        state: State::new(),
    });
    let state = core.state;
    let watched = Rc::clone(&core);
    let (handle, _) = Handle::new(core, |core| {
        core.stop();
    });
    effect(move || {
        // A cancel hook can write the key while this effect runs, and a
        // running effect is not queued again. So it looks once more. That
        // ends: after the first turn no call is left whose hook could run.
        while untrack({
            let key = key();
            || watched.change_key(key)
        }) {}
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
    /// Whether the key changed and the scope is still there.
    fn change_key(self: &Rc<Self>, key: Option<K>) -> bool {
        if *self.key.borrow() == key {
            return false;
        }
        let some = key.is_some();
        let old = self.key.replace(key);
        drop(old);
        if !self.stop() {
            return false;
        }
        batch(|| {
            self.state.set_value(None);
            self.state.set_error(None);
            // Also without a driver: the server shows a load that will run.
            self.state.set_running(some);
        });
        if some {
            self.schedule(Duration::ZERO);
        }
        true
    }

    /// Never at once: an island can be hydrating now.
    fn schedule(self: &Rc<Self>, after: Duration) {
        if let Some(driver) = &self.driver {
            let core = Rc::clone(self);
            let key = driver.at(after, move || core.start());
            // A cancel hook can have asked for a request already.
            if let Phase::Due(old) = self.phase.replace(Phase::Due(key)) {
                driver.remove(old);
            }
        }
    }

    fn start(self: &Rc<Self>) {
        let key = self.key.borrow().clone();
        let (Some(driver), Some(key)) = (&self.driver, key) else {
            return;
        };
        let stops = self.stops.get();
        let core = Rc::clone(self);
        let call = Call::start(
            driver,
            self.limit.get(),
            |cancel| (self.fetch)(key, cancel),
            move |answer| core.finish(answer),
        );
        if self.stops.get() == stops {
            self.phase.replace(Phase::Running { call, again: false });
        } else {
            // The function ended its own scope or changed its key.
            call.end(driver, false);
        }
    }

    /// Ends what waits or runs. `false` when code of the app stopped the load
    /// once more in the meantime: the caller must not go on then.
    fn stop(&self) -> bool {
        let stops = self.stops.get() + 1;
        self.stops.set(stops);
        let phase = self.phase.replace(Phase::Idle);
        let Some(driver) = &self.driver else {
            return true;
        };
        match phase {
            Phase::Idle => {}
            Phase::Due(timer) => driver.remove(timer),
            Phase::Running { call, .. } => call.end(driver, false),
        }
        self.stops.get() == stops
    }

    fn finish(self: &Rc<Self>, answer: Option<Result<T, E>>) {
        let Some(driver) = &self.driver else {
            return;
        };
        let Phase::Running { call, again } = self.phase.replace(Phase::Idle) else {
            return;
        };
        let stops = self.stops.get();
        call.end(driver, answer.is_some());
        if self.stops.get() != stops {
            return;
        }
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
            // A cancel hook can have asked for a request too.
            let due = matches!(&*self.phase.borrow(), Phase::Due(_));
            self.state.set_running(due);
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
        if self.state.value.0.with_untracked(Option::is_none) {
            return;
        }
        if matches!(&*core.phase.borrow(), Phase::Running { .. }) {
            if !core.stop() {
                return;
            }
            core.schedule(Duration::ZERO);
        }
        self.state.value.1.update(|value| {
            if let Some(value) = value {
                f(value);
            }
        });
    }
}

struct Starting<'a>(&'a Cell<bool>);

impl Drop for Starting<'_> {
    fn drop(&mut self) {
        self.0.set(false);
    }
}

type OnDone<I, T, E> = Rc<RefCell<dyn FnMut(&I, &Result<T, Failure<E>>)>>;
type Done<I, T, E> = RefCell<Option<OnDone<I, T, E>>>;

fn result_of<T, E>(answer: Option<Result<T, E>>) -> Result<T, Failure<E>> {
    match answer {
        Some(answer) => answer.map_err(Failure::Failed),
        None => Err(Failure::TimedOut),
    }
}

/// `done` can end the scope, which takes the function out of its place, and it
/// can panic. So it runs from a copy, with no borrow of the place.
fn tell<I, T, E>(done: &Done<I, T, E>, input: &I, result: &Result<T, Failure<E>>) {
    let done = done.borrow().clone();
    if let Some(done) = done {
        (done.borrow_mut())(input, result);
    }
}

pub struct WriteCore<I, T, E> {
    driver: Option<Rc<Driver>>,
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
    I: Clone + 'static,
    T: 'static,
    E: 'static,
    F: Future<Output = Result<T, E>> + 'static,
{
    let core = Rc::new(WriteCore {
        driver: current(),
        send: Box::new(move |input, cancel| Box::pin(send(input, cancel))),
        limit: Cell::new(Duration::from_secs(60)),
        call: RefCell::new(None),
        busy: Cell::new(false),
        done: RefCell::new(None),
        alive: Cell::new(true),
        state: State::new(),
    });
    let state = core.state;
    // The request goes on: to stop it here would not undo it on the server.
    let (handle, _) = Handle::new(core, |core| {
        core.alive.set(false);
        let done = core.done.take();
        drop(done);
    });
    Write {
        core: handle,
        state,
    }
}

impl<I: Clone + 'static, T: 'static, E: 'static> Write<I, T, E> {
    pub fn on_done(self, f: impl FnMut(&I, &Result<T, Failure<E>>) + 'static) -> Self {
        if let Some(core) = self.core.get() {
            core.done.replace(Some(Rc::new(RefCell::new(f))));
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
        if core.busy.replace(true) {
            return false;
        }
        // `send` is code of the app: a panic there must not block the next run.
        let starting = Starting(&core.busy);
        let (finished, sent) = (Rc::clone(&core), input.clone());
        let call = Call::start(
            driver,
            core.limit.get(),
            |cancel| (core.send)(input, cancel),
            move |answer| finished.finish(&sent, answer),
        );
        std::mem::forget(starting);
        core.call.replace(Some(call));
        if !core.alive.get() {
            return true;
        }
        batch(|| {
            self.state.value.1.set(None);
            self.state.set_error(None);
            self.state.set_running(true);
        });
        true
    }
}

impl<I: 'static, T: 'static, E: 'static> WriteCore<I, T, E> {
    fn finish(&self, input: &I, answer: Option<Result<T, E>>) {
        let call = self.call.take();
        if let (Some(call), Some(driver)) = (call, &self.driver) {
            call.end(driver, answer.is_some());
        }
        self.busy.set(false);
        if !self.alive.get() {
            return;
        }
        let result = result_of(answer);
        batch(|| {
            // First the state: `done` can end the scope, and its signals.
            self.state.set_running(false);
            tell(&self.done, input, &result);
            // `done` can also start the next run, whose state is newer.
            if self.alive.get() && !self.busy.get() {
                match result {
                    Ok(value) => self.state.value.1.set(Some(value)),
                    Err(error) => self.state.set_error(Some(error)),
                }
            }
        });
    }
}

pub struct WriteEachCore<K, I, T, E> {
    driver: Option<Rc<Driver>>,
    key: Box<dyn Fn(&I) -> K>,
    send: Function<I, T, E>,
    limit: Cell<Duration>,
    /// The keys that are busy, from the start of `run` to the end of the call.
    calls: RefCell<Vec<(K, Option<Call>)>>,
    done: Done<I, T, E>,
    alive: Cell<bool>,
    running: Pair<Vec<(K, I)>>,
}

/// The handle of a write that runs once at a time for each key.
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

/// Like [`write`], for many things at a time. `key` says which one an input is
/// about.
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
    let core = Rc::new(WriteEachCore {
        driver: current(),
        key: Box::new(key),
        send: Box::new(move |input, cancel| Box::pin(send(input, cancel))),
        limit: Cell::new(Duration::from_secs(60)),
        calls: RefCell::default(),
        done: RefCell::new(None),
        alive: Cell::new(true),
        running: signal(Vec::new()),
    });
    let running = core.running.0;
    let (handle, _) = Handle::new(core, |core| {
        core.alive.set(false);
        let done = core.done.take();
        drop(done);
    });
    WriteEach {
        core: handle,
        running,
    }
}

/// Frees a key when `send` panics.
struct StartingKey<'a, K: PartialEq, I, T, E>(&'a WriteEachCore<K, I, T, E>, &'a K);

impl<K: PartialEq, I, T, E> Drop for StartingKey<'_, K, I, T, E> {
    fn drop(&mut self) {
        self.0.free(self.1);
    }
}

impl<K: PartialEq, I, T, E> WriteEachCore<K, I, T, E> {
    fn free(&self, key: &K) {
        self.calls.borrow_mut().retain(|(busy, _)| busy != key);
    }
}

impl<K, I, T, E> WriteEach<K, I, T, E>
where
    K: Clone + PartialEq + 'static,
    I: Clone + 'static,
    T: 'static,
    E: 'static,
{
    pub fn on_done(self, f: impl FnMut(&I, &Result<T, Failure<E>>) + 'static) -> Self {
        if let Some(core) = self.core.get() {
            core.done.replace(Some(Rc::new(RefCell::new(f))));
        }
        self
    }

    /// The input that is on its way for `key`. The running effect subscribes.
    pub fn running(self, key: &K) -> Option<I> {
        self.running.with(|running| {
            let found = running.iter().find(|(busy, _)| busy == key);
            found.map(|(_, input)| input.clone())
        })
    }

    /// `false`, and no request, while the last one of the same key runs.
    pub fn run(self, input: I) -> bool {
        let Some(core) = self.core.get() else {
            return false;
        };
        let Some(driver) = &core.driver else {
            return false;
        };
        let key = (core.key)(&input);
        if core.calls.borrow().iter().any(|(busy, _)| *busy == key) {
            return false;
        }
        core.calls.borrow_mut().push((key.clone(), None));
        let starting = StartingKey(&core, &key);
        let (finished, its_key, sent) = (Rc::clone(&core), key.clone(), input.clone());
        let call = Call::start(
            driver,
            core.limit.get(),
            |cancel| (core.send)(input.clone(), cancel),
            move |answer| finished.finish(&its_key, &sent, answer),
        );
        std::mem::forget(starting);
        if let Some((_, place)) = core
            .calls
            .borrow_mut()
            .iter_mut()
            .find(|(busy, _)| *busy == key)
        {
            *place = Some(call);
        }
        if core.alive.get() {
            core.running.1.update(|running| running.push((key, input)));
        }
        true
    }
}

impl<K, I, T, E> WriteEachCore<K, I, T, E>
where
    K: PartialEq + 'static,
    I: 'static,
    T: 'static,
    E: 'static,
{
    fn finish(&self, key: &K, input: &I, answer: Option<Result<T, E>>) {
        let call = {
            let mut calls = self.calls.borrow_mut();
            let found = calls.iter_mut().find(|(busy, _)| busy == key);
            found.and_then(|(_, call)| call.take())
        };
        // The key stays busy while a cancel hook runs.
        if let (Some(call), Some(driver)) = (call, &self.driver) {
            call.end(driver, answer.is_some());
        }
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
