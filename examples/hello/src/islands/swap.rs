//! The island of `/swap`. It shows that a form swap disposes the old instance
//! and mounts the new one one time.

use weave::{DomElement, View, island, shared_signal, signal, view};
#[cfg(target_arch = "wasm32")]
use weave::{effect, on_cleanup};

/// Adds one to a counter attribute of `<html>`. A swap does not replace
/// `<html>`, so the counters stay.
#[cfg(target_arch = "wasm32")]
fn bump(root: &DomElement, name: &str) {
    let count: u32 = root
        .get_attribute(name)
        .and_then(|value| value.parse().ok())
        .unwrap_or(0);
    let _ = root.set_attribute(name, &(count + 1).to_string());
}

/// A button, a subscription to a shared signal and the counters of both.
#[island]
pub fn SwapProbe() -> View {
    let (clicks, set_clicks) = signal(0_u32);
    let (ping, set_ping) = shared_signal("swap-ping", || 0_u32);

    #[cfg(target_arch = "wasm32")]
    let subscribe = move |node: DomElement| {
        let Some(root) = node.owner_document().and_then(|d| d.document_element()) else {
            return;
        };
        bump(&root, "data-swap-mounts");
        let cleaned = root.clone();
        on_cleanup(move || bump(&cleaned, "data-swap-cleanups"));
        effect(move || {
            let _ = ping.get();
            bump(&root, "data-swap-runs");
        });
    };
    #[cfg(not(target_arch = "wasm32"))]
    let subscribe = move |_: DomElement| {
        let _ = ping;
    };

    view! {
        <section on:mount=subscribe>
            <button id="swap-count" type="button" on:click=move |_| {
                set_clicks.update(|n| *n += 1);
                set_ping.update(|n| *n += 1);
            }>
                "Count: " {clicks}
            </button>
        </section>
    }
}
