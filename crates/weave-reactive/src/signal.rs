//! Signals: values that record their readers.

use std::any::Any;
use std::cell::RefCell;
use std::marker::PhantomData;
use std::rc::Rc;

use crate::batch::{self, Borrow, Borrowed};
use crate::runtime::{self, Id, Owner};

/// The read half of a signal. It is a `Copy` handle, so a closure can capture it by value.
///
/// Signal handles belong to the thread-local runtime and are neither `Send` nor `Sync`:
///
/// ```compile_fail,E0277
/// fn assert_send<T: Send>() {}
/// assert_send::<weave_reactive::ReadSignal<i32>>();
/// ```
///
/// ```compile_fail,E0277
/// fn assert_sync<T: Sync>() {}
/// assert_sync::<weave_reactive::ReadSignal<i32>>();
/// ```
pub struct ReadSignal<T> {
    id: Id,
    ty: PhantomData<fn() -> T>,
    not_send_sync: PhantomData<*const ()>,
}

/// The write half of a signal.
///
/// Signal handles belong to the thread-local runtime and are neither `Send` nor `Sync`:
///
/// ```compile_fail,E0277
/// fn assert_send<T: Send>() {}
/// assert_send::<weave_reactive::WriteSignal<i32>>();
/// ```
///
/// ```compile_fail,E0277
/// fn assert_sync<T: Sync>() {}
/// assert_sync::<weave_reactive::WriteSignal<i32>>();
/// ```
pub struct WriteSignal<T> {
    id: Id,
    ty: PhantomData<fn() -> T>,
    not_send_sync: PhantomData<*const ()>,
}

impl<T> Clone for ReadSignal<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for ReadSignal<T> {}

impl<T> Clone for WriteSignal<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for WriteSignal<T> {}

/// Makes a signal with a first value. The current scope or effect owns it.
pub fn signal<T: 'static>(value: T) -> (ReadSignal<T>, WriteSignal<T>) {
    let value: Rc<RefCell<dyn Any>> = Rc::new(RefCell::new(value));
    let id = runtime::with(|runtime| runtime.insert_signal(value));
    pair(id)
}

pub(crate) fn signal_in_owner<T: 'static>(
    value: T,
    owner: Option<Owner>,
) -> (ReadSignal<T>, WriteSignal<T>) {
    let value: Rc<RefCell<dyn Any>> = Rc::new(RefCell::new(value));
    let id = runtime::with(|runtime| runtime.insert_signal_in(value, owner));
    pair(id)
}

impl<T> ReadSignal<T> {
    pub(crate) fn id(self) -> Id {
        self.id
    }
}

pub(crate) fn pair<T>(id: Id) -> (ReadSignal<T>, WriteSignal<T>) {
    (
        ReadSignal {
            id,
            ty: PhantomData,
            not_send_sync: PhantomData,
        },
        WriteSignal {
            id,
            ty: PhantomData,
            not_send_sync: PhantomData,
        },
    )
}

fn value_of(id: Id, track: bool, borrow: Borrow) -> (Rc<RefCell<dyn Any>>, Borrowed) {
    runtime::with(|runtime| {
        if track {
            runtime.track(id);
        }
        let value = runtime.signals.get(&id).map(|slot| Rc::clone(&slot.value));
        value.map(|value| (value, Borrowed::count(runtime, borrow)))
    })
    .expect("the signal was read or written after its scope was disposed")
}

impl<T: 'static> ReadSignal<T> {
    /// Reads the value by reference. The running effect subscribes to the signal.
    ///
    /// Effects that a write inside `f` would run wait until the outermost
    /// `with` ends. Memos run at once, except one whose own value `f` reads.
    ///
    /// # Panics
    ///
    /// Panics if the scope that owns the signal was disposed.
    pub fn with<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        self.read(true, f)
    }

    /// Reads the value by reference. The running effect does not subscribe.
    pub fn with_untracked<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        self.read(false, f)
    }

    fn read<R>(&self, track: bool, f: impl FnOnce(&T) -> R) -> R {
        let (value, borrowed) = value_of(self.id, track, Borrow::Read);
        let result = f(value
            .borrow()
            .downcast_ref::<T>()
            .expect("a signal keeps the type it was made with"));
        drop(borrowed);
        batch::flush();
        result
    }
}

impl<T: Clone + 'static> ReadSignal<T> {
    /// Returns a clone of the value. The running effect subscribes to the signal.
    pub fn get(&self) -> T {
        self.with(T::clone)
    }

    /// Returns a clone of the value. The running effect does not subscribe.
    pub fn get_untracked(&self) -> T {
        self.with_untracked(T::clone)
    }
}

impl<T: 'static> WriteSignal<T> {
    /// Replaces the value, then runs the effects that read the signal.
    pub fn set(&self, value: T) {
        self.update(|current| *current = value);
    }

    /// Changes the value in place, then runs the effects that read the signal.
    /// Effects and memos that a write inside `f` would run wait until `f` ends.
    ///
    /// # Panics
    ///
    /// Panics if the scope that owns the signal was disposed.
    pub fn update(&self, f: impl FnOnce(&mut T)) {
        let (value, borrowed) = value_of(self.id, false, Borrow::Write);
        {
            let mut value = value.borrow_mut();
            f(value
                .downcast_mut::<T>()
                .expect("a signal keeps the type it was made with"));
        }
        drop(borrowed);
        runtime::with(|runtime| runtime.enqueue_subscribers(self.id));
        batch::flush();
    }
}
