//! From a signal or a closure to a Surface [`Live`] value (ADR 0032).

use surface_material_html::Live;
use weave_reactive::ReadSignal;

/// What [`live`] takes: a [`ReadSignal`] or a closure.
pub trait IntoLive<T> {
    /// Makes the live value.
    fn into_live(self) -> Live<T>;
}

impl<T: Clone + Send + Sync + 'static> IntoLive<T> for ReadSignal<T> {
    fn into_live(self) -> Live<T> {
        from_fn(move || self.get())
    }
}

impl<T: Clone + Send + Sync + 'static, F: Fn() -> T + 'static> IntoLive<T> for F {
    fn into_live(self) -> Live<T> {
        from_fn(self)
    }
}

#[cfg(target_arch = "wasm32")]
fn from_fn<T: 'static>(read: impl Fn() -> T + 'static) -> Live<T> {
    crate::bind::install();
    Live::new(read)
}

// A signal is not `Send`, and the view of a page must be.
#[cfg(not(target_arch = "wasm32"))]
fn from_fn<T: Clone + Send + Sync + 'static>(read: impl Fn() -> T + 'static) -> Live<T> {
    Live::fixed(read())
}

/// Makes the value for a `live_…` option of a component from a signal or a
/// closure that reads signals.
///
/// In an island in the browser, the component changes in place when a signal
/// changes. On the server, the source is read once, at this call, and the
/// component has its first state.
///
/// Make each live value with this function. It also brings the code that
/// follows a value into the WebAssembly of the app, so an app that does not
/// call it does not pay for that code. A value of `Live::new` is followed only
/// when something on the page called `live` or [`crate::live_tabs`] before, so
/// do not rely on it.
///
/// ```
/// use weave_reactive::signal;
/// use weave_surface::{ButtonAction, ButtonOptions, button, live, on_event};
///
/// let (saving, _) = signal(false);
/// let (text, _) = signal(String::new());
/// let action = ButtonAction::Command(on_event(|_| { /* save it */ }));
/// let save = button(
///     ButtonOptions::new("save", "Save", action)
///         .live_disabled(live(move || saving.get() || text.with(String::is_empty))),
/// );
/// assert!(save.is_some());
/// ```
pub fn live<T>(source: impl IntoLive<T>) -> Live<T> {
    source.into_live()
}
