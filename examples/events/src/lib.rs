//! Islands for the browser tests of `event_source` (ADR 0019) and of component
//! styles (ADR 0023).

weave::app!();

/// The sign for a browser test that the island has its listeners: an
/// `on:mount` hook runs after them, and only in the browser.
pub fn mark_ready(node: weave::DomElement) {
    #[cfg(target_arch = "wasm32")]
    let _ = node.set_attribute("data-hydrated", "true");
    #[cfg(not(target_arch = "wasm32"))]
    let _ = node;
}
