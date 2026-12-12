//! A small island that reads a signal from outside of its scope.
//!
//! The demo mounts and unmounts it from `canvas_demo`, to show that an
//! unmounted island does not react to a write of that signal.

use weave::{ReadSignal, View, island, signal, view};

#[cfg(target_arch = "wasm32")]
use std::cell::RefCell;
#[cfg(target_arch = "wasm32")]
use weave::WriteSignal;

#[cfg(target_arch = "wasm32")]
thread_local! {
    /// A signal with no scope: it outlives the island.
    static GLOBAL: (ReadSignal<u32>, WriteSignal<u32>) = signal(0);
    static HANDLES: RefCell<Vec<weave::Mounted>> = const { RefCell::new(Vec::new()) };
}

#[cfg(target_arch = "wasm32")]
fn outer() -> ReadSignal<u32> {
    GLOBAL.with(|global| global.0)
}

#[cfg(not(target_arch = "wasm32"))]
fn outer() -> ReadSignal<u32> {
    signal(0).0
}

#[island]
pub fn Tiny(label: String) -> View {
    let count = outer();
    #[cfg(target_arch = "wasm32")]
    weave::effect(move || {
        // Counts the runs of this effect, for the manual check.
        let body = web_sys::window()
            .and_then(|window| window.document())
            .and_then(|document| document.body());
        if let Some(body) = body {
            let _ = count.get();
            let before: u32 = body
                .get_attribute("data-tiny-runs")
                .and_then(|text| text.parse().ok())
                .unwrap_or(0);
            let _ = body.set_attribute("data-tiny-runs", &(before + 1).to_string());
        }
    });
    view! { <span id="tiny">{label} ": " {move || count.get().to_string()}</span> }
}

/// Mounts one `Tiny` island with `mount_islands_with_handles`.
#[cfg(target_arch = "wasm32")]
pub fn mount_tiny() {
    let _ = outer();
    let Some(document) = web_sys::window().and_then(|window| window.document()) else {
        return;
    };
    let (Some(slot), Ok(element)) = (
        document.get_element_by_id("tiny-slot"),
        document.create_element("weave-island"),
    ) else {
        return;
    };
    let _ = element.set_attribute("data-name", "Tiny");
    let _ = element.set_attribute("data-props", r#"{"label":"count"}"#);
    let _ = slot.append_child(&element);
    let Some(entry) = crate::ISLANDS.iter().find(|entry| entry.name == "Tiny") else {
        return;
    };
    let handles = weave::mount_islands_with_handles(std::slice::from_ref(entry));
    HANDLES.with(|all| all.borrow_mut().extend(handles));
}

#[cfg(target_arch = "wasm32")]
pub fn unmount_tiny() {
    let handles = HANDLES.with(|all| std::mem::take(&mut *all.borrow_mut()));
    for mounted in handles {
        mounted.unmount();
    }
}

#[cfg(target_arch = "wasm32")]
pub fn bump() {
    GLOBAL.with(|global| global.1.update(|value| *value += 1));
}
