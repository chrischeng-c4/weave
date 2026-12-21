use std::marker::PhantomData;
use std::time::Duration;

/// A function that waits for the calls to stop.
pub struct Debounce<V>(PhantomData<*const V>);

impl<V> Clone for Debounce<V> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<V> Copy for Debounce<V> {}

impl<V: 'static> Debounce<V> {
    pub fn call(self, _value: V) {
        unimplemented!()
    }

    pub fn flush(self) {
        unimplemented!()
    }

    pub fn cancel(self) {
        unimplemented!()
    }
}

/// Runs `f` with the last value when no call came for `after`.
pub fn debounce<V: 'static>(_after: Duration, _f: impl FnMut(V) + 'static) -> Debounce<V> {
    unimplemented!()
}
