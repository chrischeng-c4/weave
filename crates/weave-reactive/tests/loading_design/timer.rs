//! A timeout that can pause.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use super::driver::{Driver, Handle, TimerKey, current};

pub type Timer = Handle<TimerCore>;

pub struct TimerCore {
    driver: Option<Rc<Driver>>,
    after: Duration,
    run: RefCell<Box<dyn FnMut()>>,
    state: Cell<State>,
    /// Set when no scope owns the timer: it goes away after it ran.
    ownerless: Cell<Option<Timer>>,
}

#[derive(Clone, Copy)]
enum State {
    Due(TimerKey),
    Paused(Duration),
    Done,
}

/// Runs `f` once, `after` from now, unless the running scope ends first.
pub fn timeout(after: Duration, f: impl FnMut() + 'static) -> Timer {
    let core = Rc::new(TimerCore {
        driver: current(),
        after,
        run: RefCell::new(Box::new(f)),
        state: Cell::new(State::Done),
        ownerless: Cell::new(None),
    });
    core.start(after);
    let (timer, owned) = Handle::new(Rc::clone(&core), |core| core.stop(State::Done));
    if !owned {
        core.ownerless.set(Some(timer));
    }
    timer
}

impl TimerCore {
    fn start(self: &Rc<Self>, after: Duration) {
        self.stop(State::Done);
        if let Some(driver) = &self.driver {
            let core = Rc::clone(self);
            let key = driver.at(after, move || {
                core.state.set(State::Done);
                (core.run.borrow_mut())();
                // It can have started itself again.
                if let (State::Done, Some(timer)) = (core.state.get(), core.ownerless.get()) {
                    timer.release();
                }
            });
            self.state.set(State::Due(key));
        }
    }

    fn stop(&self, state: State) {
        if let (State::Due(key), Some(driver)) = (self.state.replace(state), &self.driver) {
            driver.remove(key);
        }
    }
}

impl Timer {
    /// Stops the time and keeps what is left.
    pub fn pause(self) {
        if let Some(core) = self.get()
            && let (State::Due((at, _)), Some(driver)) = (core.state.get(), &core.driver)
        {
            core.stop(State::Paused(at.saturating_sub(driver.now())));
        }
    }

    /// Goes on with the time that was left.
    pub fn resume(self) {
        if let Some(core) = self.get()
            && let State::Paused(left) = core.state.get()
        {
            core.start(left);
        }
    }

    /// Starts again with the whole time, also after it ran.
    pub fn restart(self) {
        if let Some(core) = self.get() {
            core.start(core.after);
        }
    }
}
