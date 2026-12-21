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
    });
    core.start(after);
    Handle::new(core, |core| core.stop(State::Done))
}

impl TimerCore {
    fn start(self: &Rc<Self>, after: Duration) {
        self.stop(State::Done);
        if let Some(driver) = &self.driver {
            let core = Rc::clone(self);
            let key = driver.at(after, move || {
                core.state.set(State::Done);
                (core.run.borrow_mut())();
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
