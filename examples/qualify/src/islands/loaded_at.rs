//! When the page was loaded. An island outside of `<main>`, so the swap of an
//! enhanced form keeps it, and a load of the page changes it (M5).

use weave::{View, island, signal, view};

/// The time of now, to the millisecond.
#[cfg(target_arch = "wasm32")]
fn now() -> String {
    let now = js_sys::Date::new_0();
    format!(
        "loaded at {:02}:{:02}:{:02}.{:03}",
        now.get_hours(),
        now.get_minutes(),
        now.get_seconds(),
        now.get_milliseconds()
    )
}

#[cfg(not(target_arch = "wasm32"))]
fn now() -> String {
    String::new()
}

#[island]
pub fn LoadedAt() -> View {
    let (at, set_at) = signal("loaded at: no script ran".to_owned());
    view! { <p id="loaded" on:mount=move |_| set_at.set(now())>{at}</p> }
}
