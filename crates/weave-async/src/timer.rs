use std::marker::PhantomData;
use std::time::Duration;

/// A timer of [`timeout`] or [`interval`].
#[derive(Clone, Copy)]
pub struct Timer(PhantomData<*const ()>);

impl Timer {
    pub fn pause(self) {
        unimplemented!()
    }

    pub fn resume(self) {
        unimplemented!()
    }

    pub fn restart(self) {
        unimplemented!()
    }

    pub fn cancel(self) {
        unimplemented!()
    }
}

/// Runs `f` once, `after` from now.
pub fn timeout(_after: Duration, _f: impl FnMut(Timer) + 'static) -> Timer {
    unimplemented!()
}

/// Runs `f` each time `every` has passed.
pub fn interval(_every: Duration, _f: impl FnMut(Timer) + 'static) -> Timer {
    unimplemented!()
}
