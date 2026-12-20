/// The sign for a browser test that the island has its listeners: an
/// `on:mount` hook runs after them, and only in the browser.
pub fn mark_ready(node: weave::DomElement) {
    #[cfg(target_arch = "wasm32")]
    let _ = node.set_attribute("data-hydrated", "true");
    #[cfg(not(target_arch = "wasm32"))]
    let _ = node;
}
