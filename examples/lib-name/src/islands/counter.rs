//! A button that counts its clicks. It marks itself when the browser has hydrated it.

use weave::{DomElement, View, island, signal, view};

#[cfg(target_arch = "wasm32")]
fn mark_hydrated(node: DomElement) {
    let _ = node.set_attribute("data-hydrated", "true");
}

#[cfg(not(target_arch = "wasm32"))]
fn mark_hydrated(_node: DomElement) {}

#[island]
pub fn Counter(initial: i32) -> View {
    let (count, set_count) = signal(initial);
    view! {
        <button id="counter" on:mount=mark_hydrated on:click=move |_| set_count.update(|count| *count += 1)>
            "Count: " {count}
        </button>
    }
}
