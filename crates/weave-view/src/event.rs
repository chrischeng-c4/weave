//! The event that a listener receives.

/// A DOM event. It has a value only in the browser.
///
/// The type exists on the server so that island code compiles there, but the
/// server never makes one and never calls a listener.
pub struct Event {
    #[cfg(target_arch = "wasm32")]
    inner: web_sys::Event,
    #[cfg(not(target_arch = "wasm32"))]
    _server: (),
}

#[cfg(target_arch = "wasm32")]
impl Event {
    pub(crate) fn new(inner: web_sys::Event) -> Self {
        Self { inner }
    }

    /// Stops the default action of the browser, for example a form submit.
    pub fn prevent_default(&self) {
        self.inner.prevent_default();
    }

    /// The `value` of the `<input>` that the event came from.
    pub fn target_value(&self) -> Option<String> {
        use wasm_bindgen::JsCast;
        let target = self.inner.target()?;
        let input = target.dyn_into::<web_sys::HtmlInputElement>().ok()?;
        Some(input.value())
    }

    /// The `web_sys` event, for anything this type does not cover.
    pub fn raw(&self) -> &web_sys::Event {
        &self.inner
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Event {
    /// Stops the default action of the browser, for example a form submit.
    pub fn prevent_default(&self) {}

    /// The `value` of the `<input>` that the event came from.
    pub fn target_value(&self) -> Option<String> {
        None
    }
}
