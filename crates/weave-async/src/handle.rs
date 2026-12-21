//! `Copy` handles to values that a scope owns.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::marker::PhantomData;
use std::rc::Rc;

use weave_reactive::on_cleanup;

use crate::driver::Driver;

/// A value and the driver that it was kept for.
type Entry = (Driver, Rc<dyn Any>);

thread_local! {
    static HANDLES: RefCell<HashMap<u64, Entry>> = RefCell::default();
    static NEXT: Cell<u64> = const { Cell::new(0) };
}

/// The number of a value. After the value is released it finds nothing, so a
/// late call does nothing. It stays in its thread.
pub(crate) struct Handle<C> {
    id: u64,
    value: PhantomData<*const C>,
}

impl<C> Clone for Handle<C> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<C> Copy for Handle<C> {}

impl<C: 'static> Handle<C> {
    /// A handle that finds nothing until [`Handle::keep`].
    pub(crate) fn new() -> Self {
        let id = NEXT.get() + 1;
        NEXT.set(id);
        Self {
            id,
            value: PhantomData,
        }
    }

    /// Keeps `value` until the running scope ends, and then runs `end` on it.
    /// `true` when a scope owns it. Nothing is kept without a call of this: a
    /// server has no use for a value, and no scope may ever end there.
    pub(crate) fn keep(
        self,
        driver: &Driver,
        value: &Rc<C>,
        end: impl FnOnce(&C) + 'static,
    ) -> bool {
        let entry: Entry = (driver.clone(), Rc::clone(value) as Rc<dyn Any>);
        HANDLES.with_borrow_mut(|handles| handles.insert(self.id, entry));
        // Outside a scope, `on_cleanup` drops its function at once.
        let owned = Rc::new(());
        let held = Rc::downgrade(&owned);
        on_cleanup(move || {
            drop(owned);
            if let Some(value) = self.get() {
                self.release();
                end(&value);
            }
        });
        held.strong_count() > 0
    }

    /// Forgets the value.
    pub(crate) fn release(self) {
        let old = HANDLES.with_borrow_mut(|handles| handles.remove(&self.id));
        drop(old);
    }

    pub(crate) fn get(self) -> Option<Rc<C>> {
        let found = HANDLES
            .with_borrow(|handles| handles.get(&self.id).map(|(_, value)| Rc::clone(value)))?;
        found.downcast().ok()
    }
}

/// Forgets the values of one driver.
pub(crate) fn release_all(driver: &Driver) {
    let old: Vec<_> = HANDLES.with_borrow_mut(|handles| {
        handles
            .extract_if(|_, (owner, _)| owner.is(driver))
            .collect()
    });
    drop(old);
}

/// The number of values that are kept in this thread.
pub(crate) fn kept() -> usize {
    HANDLES.with_borrow(HashMap::len)
}
