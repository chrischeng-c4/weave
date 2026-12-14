//! Second independent island demonstrating cross-island `shared_signal` state.

use weave::{View, island, shared_signal, view};

#[island]
pub fn ConsoleSummary() -> View {
    let (filter, _) = shared_signal("console_filter", || String::from("all"));

    view! {
        <div
            id="island-summary-root"
            class="island-summary"
            on:mount=move |el| {
                #[cfg(target_arch = "wasm32")]
                {
                    let _ = el.set_attribute("data-hydrated", "true");
                }
                #[cfg(not(target_arch = "wasm32"))]
                let _ = el;
            }
        >
            <span>"Active shared filter: "</span>
            <strong id="shared-filter-value">{filter}</strong>
        </div>
    }
}
