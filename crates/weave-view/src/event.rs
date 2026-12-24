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

    /// The `value` of the `<input>`, `<textarea>` or `<select>` that the
    /// event came from. `None` for any other target.
    pub fn target_value(&self) -> Option<String> {
        use wasm_bindgen::JsCast;
        let target = self.inner.target()?;
        if let Some(input) = target.dyn_ref::<web_sys::HtmlInputElement>() {
            return Some(input.value());
        }
        if let Some(area) = target.dyn_ref::<web_sys::HtmlTextAreaElement>() {
            return Some(area.value());
        }
        target
            .dyn_ref::<web_sys::HtmlSelectElement>()
            .map(web_sys::HtmlSelectElement::value)
    }

    /// Whether the checkbox, switch or radio that the event came from is on.
    /// `None` for any other target.
    pub fn target_checked(&self) -> Option<bool> {
        use wasm_bindgen::JsCast;
        let target = self.inner.target()?;
        let input = target.dyn_ref::<web_sys::HtmlInputElement>()?;
        matches!(input.type_().as_str(), "checkbox" | "radio").then(|| input.checked())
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

    /// The `value` of the `<input>`, `<textarea>` or `<select>` that the
    /// event came from. `None` for any other target.
    pub fn target_value(&self) -> Option<String> {
        None
    }

    /// Whether the checkbox, switch or radio that the event came from is on.
    /// `None` for any other target.
    pub fn target_checked(&self) -> Option<bool> {
        None
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::Event;

    #[test]
    fn server_event_methods_are_noops() {
        let ev = Event { _server: () };
        ev.prevent_default();
        assert_eq!(ev.target_value(), None);
        assert_eq!(ev.target_checked(), None);
    }
}
