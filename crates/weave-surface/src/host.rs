//! [`WeaveHost`] and [`WeaveHandler`] bridging `surface-material-html` to Weave.

use std::fmt;

use surface_material_html::Host;
use weave_view::{Event as WeaveEvent, View};

/// Surface [`Host`] implementation targeting Weave's [`View`] tree.
///
/// - `Slot` is [`weave_view::View`], allowing arbitrary `view!` trees inside
///   Surface component slots (card bodies, dialog content, menu triggers, table
///   cells, scaffold regions).
/// - `Handler` is [`WeaveHandler`], which boxes event closures on `wasm32` and
///   compiles down to a zero-sized `Send` stub on the server.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct WeaveHost;

impl Host for WeaveHost {
    type Slot = View;
    type Handler = WeaveHandler;
}

/// Event handler attached to Surface elements inside Weave islands.
///
/// On `wasm32`, wraps a `Box<dyn FnMut(weave_view::Event)>` that runs when the
/// browser fires the event. On native server builds (`not(target_arch = "wasm32")`),
/// drops the closure immediately so [`WeaveHandler`] is zero-cost and `Send`.
pub struct WeaveHandler {
    #[cfg(target_arch = "wasm32")]
    inner: Box<dyn FnMut(WeaveEvent)>,
    #[cfg(not(target_arch = "wasm32"))]
    _server: (),
}

impl fmt::Debug for WeaveHandler {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WeaveHandler").finish_non_exhaustive()
    }
}

impl WeaveHandler {
    /// Creates a [`WeaveHandler`] from an event closure.
    #[cfg(target_arch = "wasm32")]
    pub fn new(handler: impl FnMut(WeaveEvent) + 'static) -> Self {
        Self {
            inner: Box::new(handler),
        }
    }

    /// Creates a [`WeaveHandler`] from an event closure.
    ///
    /// On the server, listeners never run so the closure is discarded and the
    /// resulting handler remains `Send`.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn new(handler: impl FnMut(WeaveEvent) + 'static) -> Self {
        let _ = handler;
        Self { _server: () }
    }

    /// Creates a no-op event handler.
    pub fn noop() -> Self {
        Self::new(|_| {})
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn into_fn(self) -> Box<dyn FnMut(WeaveEvent)> {
        self.inner
    }
}

impl<F> From<F> for WeaveHandler
where
    F: FnMut(WeaveEvent) + 'static,
{
    fn from(handler: F) -> Self {
        Self::new(handler)
    }
}

/// Convenience helper for creating a [`WeaveHandler`] from a closure.
pub fn on_event(handler: impl FnMut(WeaveEvent) + 'static) -> WeaveHandler {
    WeaveHandler::new(handler)
}

#[cfg(test)]
mod tests {
    use super::{WeaveHandler, on_event};

    #[test]
    fn handler_constructors_debug_and_from_work_on_server() {
        let h1 = WeaveHandler::noop();
        let h2: WeaveHandler = (|_| {}).into();
        let h3 = on_event(|_| {});
        assert!(format!("{h1:?}").contains("WeaveHandler"));
        assert!(format!("{h2:?}").contains("WeaveHandler"));
        assert!(format!("{h3:?}").contains("WeaveHandler"));
    }
}
