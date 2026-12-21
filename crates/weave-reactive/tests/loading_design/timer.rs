//! A timeout that can pause.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use super::driver::{Driver, Handle, TimerKey, current};

pub type Timer = Handle<TimerCore>;

pub struct TimerCore {
    driver: Option<Rc<Driver>>,
    after: Duration,
    run: RefCell<Box<dyn FnMut(Timer)>>,
    state: Cell<State>,
    /// The handle of this timer, for its own function.
    timer: Cell<Option<Timer>>,
    /// Without a scope, the timer goes away after it ran.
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
    let core = Rc::new(TimerCore {
        driver: current(),
        after,
        run: RefCell::new(Box::new(f)),
        state: Cell::new(State::Done),
        timer: Cell::new(None),
        owned: Cell::new(true),
    });
    core.start(after);
    let (timer, owned) = Handle::new(Rc::clone(&core), |core| core.stop(State::Done));
    core.timer.set(Some(timer));
    core.owned.set(owned);
    timer
}

impl TimerCore {
    fn start(self: &Rc<Self>, after: Duration) {
        self.stop(State::Done);
        if let Some(driver) = &self.driver {
            let core = Rc::clone(self);
            let key = driver.at(after, move || {
                core.state.set(State::Done);
                let Some(timer) = core.timer.get() else {
                    return;
                };
                (core.run.borrow_mut())(timer);
                // It can have started itself again.
                if !core.owned.get() && matches!(core.state.get(), State::Done) {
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

    /// Starts again with the whole time, also after it ran, from its own
    /// function, and after a pause: the pause is over then.
    pub fn restart(self) {
        if let Some(core) = self.get() {
            core.start(core.after);
        }
    }
}
