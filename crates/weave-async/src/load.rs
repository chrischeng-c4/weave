//! `load`: the value of a key, from a function of the app.

use std::cell::{Cell, RefCell};
use std::future::Future;
use std::mem::needs_drop;
use std::rc::Rc;
use std::time::Duration;

use weave_reactive::{ReadSignal, batch, effect, on_cleanup, untrack};

use crate::call::{Answer, Call};
use crate::cancel::{Cancel, Failure};
use crate::driver::{Driver, TimerKey};
use crate::handle::Handle;
use crate::state::State;

/// The time limit of a load that has no other.
const LIMIT: Duration = Duration::from_secs(30);

type Fetch<K, T, E> = Rc<dyn Fn(K, Cancel) -> Answer<Result<T, E>>>;

type Retry<E> = Rc<dyn Fn(&Failure<E>, u32) -> Option<Duration>>;

/// What a load waits for or runs. There is at most one request.
enum Phase {
    Idle,
    /// A request is due.
    Due(TimerKey),
    /// A new try is due, as `retry` said.
    Waiting(TimerKey),
    /// `again`: the time of the first trigger that came after the start.
    Running {
        call: Call,
        again: Option<Duration>,
    },
}

struct Core<K, T, E> {
    /// `None` without a host, as on a server.
    driver: Option<Driver>,
    fetch: Fetch<K, T, E>,
    retry: RefCell<Option<Retry<E>>>,
    limit: Cell<Duration>,
    gather: Cell<Duration>,
    key: RefCell<Option<K>>,
    phase: RefCell<Phase>,
    /// The failed tries since the last trigger.
    tries: Cell<u32>,
    /// Goes up with each stop: another key, an edit, the end of the scope.
    /// Code of the app runs at the end of a call and can cause one.
    stops: Cell<u64>,
    /// The scope is there, and with it the signals.
    alive: Cell<bool>,
    state: State<T, E>,
}

/// The value of a key, which [`load`] makes. It is `Copy`, as a signal is.
///
/// After the end of its scope, [`reload`](Load::reload) and
/// [`edit`](Load::edit) do nothing, and a read of its signals panics, as for
/// each signal.
///
/// ```compile_fail,E0277
/// fn send<T: Send>() {}
/// send::<weave_async::Load<u32, u32, u32>>();
/// ```
pub struct Load<K, T, E> {
    core: Handle<Core<K, T, E>>,
    state: State<T, E>,
}

impl<K, T, E> Clone for Load<K, T, E> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<K, T, E> Copy for Load<K, T, E> {}

/// Loads the value of `key` with `fetch`.
///
/// `key` is tracked like an effect. Another key cancels the request of the old
/// one and forgets its value and error. `None` is nothing to load. The same
/// key again does nothing. `fetch` must be safe to call many times: a trigger,
/// an edit and a retry call it again. Anything that changes data is not a
/// load.
///
/// A request never starts at once: it starts in a later step of the driver.
/// Without a driver, as on a server, `fetch` is never called, and the state is
/// the loading one when there is a key. So `key` must give the same on both
/// sides at the first build: a fact that only the browser knows goes into its
/// signal in `on:mount`.
///
/// The load stops with the running scope. The children of `<Show>` are built
/// once and then hidden, so their scope goes on: a load there is not cancelled
/// when the branch hides. Use `show` with two closures, or a `scope_slot`.
/// Make a load in the body of an island or in a slot, not in an event handler:
/// outside a scope it stays as long as the page.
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
    let state = State::new();
    let core = Rc::new(Core {
        driver: Driver::current(),
        fetch: Rc::new(move |key, cancel| Box::pin(fetch(key, cancel)) as Answer<Result<T, E>>),
        retry: RefCell::new(None),
        limit: Cell::new(LIMIT),
        gather: Cell::new(Duration::ZERO),
        key: RefCell::new(None),
        phase: RefCell::new(Phase::Idle),
        tries: Cell::new(0),
        stops: Cell::new(0),
        alive: Cell::new(true),
        state,
    });
    let handle = Handle::new();
    // Without a driver nothing is kept: a server has no use for the handle.
    if let Some(driver) = &core.driver {
        handle.keep(driver, &core, |core| {
            core.stop();
        });
    }
    // Also without a driver. The newest cleanup runs first, so this one runs
    // before the stop.
    let ends = Rc::clone(&core);
    on_cleanup(move || ends.alive.set(false));
    effect(move || {
        // A function of `on_cancel` or the drop of an old value can write the
        // key while this effect runs, and a running effect is not queued
        // again. So after such code it looks once more.
        let follow = || {
            while untrack({
                let key = key();
                || core.change_key(key)
            }) {}
        };
        // Such a function can also panic: the load follows the key first.
        match &core.driver {
            Some(driver) => driver.finishing(follow),
            None => follow(),
        }
    });
    Load {
        core: handle,
        state,
    }
}

impl<K, T, E> Core<K, T, E>
where
    K: Clone + PartialEq + 'static,
    T: PartialEq + 'static,
    E: 'static,
{
    /// `true` when the change ended a call or dropped something, so that code
    /// of the app ran, and nothing stopped the load meanwhile.
    fn change_key(self: &Rc<Self>, key: Option<K>) -> bool {
        // The function of the key or the comparison can have ended the scope.
        if *self.key.borrow() == key || !self.alive.get() {
            return false;
        }
        let some = key.is_some();
        let old_key = self.key.replace(key);
        // Without an old key there is no old value or error.
        let drops = old_key.is_some() && needs_drop::<(K, T, E)>();
        self.tries.set(0);
        let ends_a_call = matches!(*self.phase.borrow(), Phase::Running { .. });
        if !self.stop() {
            return false;
        }
        if some {
            self.schedule(Duration::ZERO, Phase::Due);
        }
        batch(|| {
            let old = (self.state.set_value(None), self.state.set_error(None));
            // Also without a driver: the server shows a load that will run.
            self.state.set_running(some);
            // Code of the app, which can end the scope: it runs last.
            drop((old_key, old));
        });
        (ends_a_call || drops) && self.alive.get()
    }

    /// Takes `phase`, and removes the timer of the one before.
    fn replace(&self, phase: Phase) {
        let old = self.phase.replace(phase);
        if let (Phase::Due(timer) | Phase::Waiting(timer), Some(driver)) = (old, &self.driver) {
            driver.remove(timer);
        }
    }

    /// Never at once: an island can be hydrating now.
    fn schedule(self: &Rc<Self>, after: Duration, phase: fn(TimerKey) -> Phase) {
        if let Some(driver) = &self.driver {
            let (core, host) = (Rc::clone(self), driver.clone());
            let due = driver.now().saturating_add(after);
            self.replace(phase(driver.at(due, move || core.start(&host))));
        }
    }

    fn start(self: &Rc<Self>, driver: &Driver) {
        let Some(key) = self.key.borrow().clone() else {
            return;
        };
        let fetch = Rc::clone(&self.fetch);
        let core = Rc::clone(self);
        let call = Call::start(
            driver,
            self.limit.get(),
            Cancel::default(),
            move |cancel| fetch(key, cancel),
            move |driver, answer| core.finish(driver, answer),
        );
        self.replace(Phase::Running { call, again: None });
    }

    /// Ends what waits or runs. `false` when code of the app stopped the load
    /// once more meanwhile: the caller must not go on then.
    fn stop(&self) -> bool {
        let stops = self.stops.get() + 1;
        self.stops.set(stops);
        let phase = self.phase.replace(Phase::Idle);
        if let Some(driver) = &self.driver {
            match phase {
                Phase::Idle => {}
                Phase::Due(timer) | Phase::Waiting(timer) => driver.remove(timer),
                Phase::Running { call, .. } => call.end(driver, false),
            }
        }
        self.stops.get() == stops
    }

    fn finish(self: &Rc<Self>, driver: &Driver, answer: Option<Result<T, E>>) {
        // Only a running call ends here: another phase keeps its timer.
        if !matches!(*self.phase.borrow(), Phase::Running { .. }) {
            return;
        }
        let Phase::Running { call, again } = self.phase.replace(Phase::Idle) else {
            return;
        };
        let stops = self.stops.get();
        call.end(driver, answer.is_some());
        if self.stops.get() != stops {
            return;
        }
        let outcome = match answer {
            Some(answer) => answer.map_err(Failure::Failed),
            None => Err(Failure::TimedOut),
        };
        let retry = self.retry.borrow().clone();
        // A trigger that waits takes the place of a retry.
        if let (Some(retry), Err(failure), None) = (retry, &outcome, again) {
            self.tries.set(self.tries.get().saturating_add(1));
            // A panic of `retry` is no new try.
            let mut wait = None;
            driver.hold(|| wait = retry(failure, self.tries.get()));
            if self.stops.get() != stops {
                return;
            }
            // `retry` can have asked for a request itself.
            let idle = matches!(*self.phase.borrow(), Phase::Idle);
            if let Some(wait) = wait
                && idle
            {
                self.schedule(wait, Phase::Waiting);
                return;
            }
        }
        self.tries.set(0);
        if let Some(first) = again {
            let due = first.saturating_add(self.gather.get());
            self.schedule(due.saturating_sub(driver.now()), Phase::Due);
        }
        batch(|| {
            let old = match outcome {
                Ok(value) => (
                    self.state.set_value(Some(value)),
                    self.state.set_error(None),
                ),
                Err(failure) => (None, self.state.set_error(Some(failure))),
            };
            let due = matches!(*self.phase.borrow(), Phase::Due(_));
            self.state.set_running(due);
            drop(old);
        });
    }

    fn edit(self: &Rc<Self>, f: impl FnOnce(&mut T)) {
        let running = matches!(*self.phase.borrow(), Phase::Running { .. });
        if running {
            if !self.stop() {
                return;
            }
            self.schedule(Duration::ZERO, Phase::Due);
        }
        self.state.value.1.update(|value| {
            if let Some(value) = value {
                f(value);
            }
        });
    }

    fn reload(self: &Rc<Self>) {
        if self.key.borrow().is_none() {
            return;
        }
        let after = match &mut *self.phase.borrow_mut() {
            Phase::Idle => self.gather.get(),
            Phase::Due(_) => return,
            Phase::Waiting(_) => Duration::ZERO,
            Phase::Running { again, .. } => {
                again.get_or_insert_with(|| {
                    self.driver.as_ref().map_or(Duration::ZERO, Driver::now)
                });
                return;
            }
        };
        self.tries.set(0);
        self.schedule(after, Phase::Due);
        self.state.set_running(true);
    }
}

impl<K, T, E> Load<K, T, E>
where
    K: Clone + PartialEq + 'static,
    T: PartialEq + 'static,
    E: 'static,
{
    /// The time that each call of the function has, from its start. It is 30
    /// seconds without this, and `Duration::MAX` is no limit.
    pub fn time_limit(self, limit: Duration) -> Self {
        if let Some(core) = self.core.get() {
            core.limit.set(limit);
        }
        self
    }

    /// A [`reload`](Load::reload) waits for `window` after the first trigger,
    /// so that more triggers join it. The first load and another key do not
    /// wait.
    pub fn gather(self, window: Duration) -> Self {
        if let Some(core) = self.core.get() {
            core.gather.set(window);
        }
        self
    }

    /// Tries a failed request again. `f` gets the error and the number of the
    /// failed tries, and gives the time to wait, or `None` to stop. While the
    /// load waits, `running` stays `true`, and `error` changes only when it
    /// gives up. There is no retry without this.
    pub fn retry(self, f: impl Fn(&Failure<E>, u32) -> Option<Duration> + 'static) -> Self {
        if let Some(core) = self.core.get() {
            let old = core.retry.replace(Some(Rc::new(f)));
            drop(old);
        }
        self
    }

    /// The last good answer for this key.
    #[must_use]
    pub fn value(self) -> ReadSignal<Option<T>> {
        self.state.value.0
    }

    /// Why the last request failed. A good answer removes it.
    #[must_use]
    pub fn error(self) -> ReadSignal<Option<Failure<E>>> {
        self.state.error.0
    }

    /// Whether a request is due, runs or is tried again.
    #[must_use]
    pub fn running(self) -> ReadSignal<bool> {
        self.state.running.0
    }

    /// Asks for a request that starts after this call. While one runs, one
    /// more follows it.
    pub fn reload(self) {
        if let Some(core) = self.core.get() {
            core.reload();
        }
    }

    /// Changes the value here, for example with the answer of a write. A
    /// request that is on its way does not know the change: it is cancelled
    /// and starts again. Without a value this does nothing. `f` must not read
    /// the value signal: it runs while the signal is borrowed.
    pub fn edit(self, f: impl FnOnce(&mut T)) {
        let Some(core) = self.core.get() else {
            return;
        };
        if self.state.value.0.with_untracked(Option::is_none) {
            return;
        }
        // A function of `on_cancel` can panic: the edit is made first.
        if let Some(driver) = &core.driver {
            driver.finishing(|| core.edit(f));
        }
    }
}
