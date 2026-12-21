//! `timeout` and `interval`.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use crate::driver::{Driver, TimerKey};
use crate::handle::Handle;

/// A timer of [`timeout`] or [`interval`]. It is `Copy`, so several handlers
/// can hold it. After [`Timer::cancel`] and after the end of its scope, its
/// functions do nothing.
///
/// ```compile_fail
/// fn send<T: Send>() {}
/// send::<weave_async::Timer>();
/// ```
#[derive(Clone, Copy)]
pub struct Timer(Handle<Core>);

struct Core {
    driver: Driver,
    after: Duration,
    repeats: bool,
    run: RefCell<Box<dyn FnMut(Timer)>>,
    state: Cell<State>,
    /// Without a scope, a timeout goes away after it ran.
    owned: Cell<bool>,
}

#[derive(Clone, Copy)]
enum State {
    Due(TimerKey),
    Paused(Duration),
    Done,
}

/// Runs `f` once, `after` from now, unless the running scope ends first. `f`
/// gets the timer itself, and can restart it.
pub fn timeout(after: Duration, f: impl FnMut(Timer) + 'static) -> Timer {
    start(after, false, Box::new(f))
}

/// Runs `f` each time `every` has passed, until the running scope ends. An
/// interval that is late runs once. An interval of zero is one millisecond.
pub fn interval(every: Duration, f: impl FnMut(Timer) + 'static) -> Timer {
    let every = if every.is_zero() {
        Duration::from_millis(1)
    } else {
        every
    };
    start(every, true, Box::new(f))
}

fn start(after: Duration, repeats: bool, run: Box<dyn FnMut(Timer)>) -> Timer {
    let timer = Timer(Handle::new());
    // Without a driver nothing is kept: `run` is dropped here.
    if let Some(driver) = Driver::current() {
        let core = Rc::new(Core {
            driver,
            after,
            repeats,
            run: RefCell::new(run),
            state: Cell::new(State::Done),
            owned: Cell::new(false),
        });
        let owned = timer
            .0
            .keep(&core.driver, &core, |core| core.stop(State::Done));
        core.owned.set(owned);
        core.start_after(timer, after);
    }
    timer
}

/// Frees a timeout without a scope when it is over after its function.
struct ReleaseWhenDone<'a>(&'a Core, Timer);

impl Drop for ReleaseWhenDone<'_> {
    fn drop(&mut self) {
        let Self(core, timer) = self;
        if !core.owned.get() && matches!(core.state.get(), State::Done) {
            timer.0.release();
        }
    }
}

/// The first tick after `now` of the grid that has `due`.
fn next_tick(due: Duration, every: Duration, now: Duration) -> Duration {
    let into = now.saturating_sub(due).as_nanos() % every.as_nanos();
    let into = Duration::new(
        u64::try_from(into / 1_000_000_000).unwrap_or(u64::MAX),
        u32::try_from(into % 1_000_000_000).unwrap_or(0),
    );
    now.saturating_add(every.saturating_sub(into))
}

impl Core {
    fn start_after(self: &Rc<Self>, timer: Timer, after: Duration) {
        self.start_at(timer, self.driver.now().saturating_add(after));
    }

    fn start_at(self: &Rc<Self>, timer: Timer, due: Duration) {
        self.stop(State::Done);
        let core = Rc::clone(self);
        let key = self.driver.at(due, move || core.fire(timer, due));
        self.state.set(State::Due(key));
    }

    fn fire(self: &Rc<Self>, timer: Timer, due: Duration) {
        self.state.set(State::Done);
        // The next tick is there before `f` runs, so `f` can pause or restart.
        if self.repeats {
            self.start_at(timer, next_tick(due, self.after, self.driver.now()));
        }
        // Also after a panic of `f`.
        let _after = ReleaseWhenDone(self, timer);
        (self.run.borrow_mut())(timer);
    }

    fn stop(&self, state: State) {
        if let State::Due(key) = self.state.replace(state) {
            self.driver.remove(key);
        }
    }
}

impl Timer {
    /// Stops the time and keeps what is left.
    pub fn pause(self) {
        if let Some(core) = self.0.get()
            && let State::Due((due, _)) = core.state.get()
        {
            core.stop(State::Paused(due.saturating_sub(core.driver.now())));
        }
    }

    /// Goes on with the time that was left.
    pub fn resume(self) {
        if let Some(core) = self.0.get()
            && let State::Paused(left) = core.state.get()
        {
            core.start_after(self, left);
        }
    }

    /// Starts again with the whole time, also after a timeout ran and after a
    /// pause: the pause is over then.
    pub fn restart(self) {
        if let Some(core) = self.0.get() {
            core.start_after(self, core.after);
        }
    }

    /// Stops the timer for good and frees its function.
    pub fn cancel(self) {
        if let Some(core) = self.0.get() {
            core.stop(State::Done);
            self.0.release();
        }
    }
}
