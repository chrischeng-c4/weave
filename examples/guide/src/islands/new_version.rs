//! A line that shows when a newer version of the app is there (ADR 0026).

use weave::{View, island, new_version, show, view};

#[island]
pub fn NewVersion() -> View {
    let new = new_version();
    view! {
        <aside id="new-version">
            {show(
                move || new.get(),
                || view! {
                    <p role="status">
                        "A new version is there. "
                        // The app decides when: a reload loses what was typed.
                        <button type="button" on:click=move |_| reload()>"Load it"</button>
                    </p>
                },
                (),
            )}
        </aside>
    }
}

fn reload() {
    #[cfg(target_arch = "wasm32")]
    if let Some(window) = web_sys::window() {
        let _ = window.location().reload();
    }
}
