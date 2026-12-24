//! A live value that `weave_surface::live` did not make (ADR 0032).

use weave::{View, island, signal, view};
use weave_surface::{ButtonAction, ButtonOptions, button, html::Live, on_event};

#[island]
pub fn Direct() -> View {
    let (off, set_off) = signal(false);
    // A signal is not `Send`, and the view of a page must be.
    #[cfg(target_arch = "wasm32")]
    let disabled = Live::new(move || off.get());
    #[cfg(not(target_arch = "wasm32"))]
    let disabled = Live::fixed(false);
    let save = button(
        ButtonOptions::new("save", "Save", ButtonAction::Command(on_event(|_| {})))
            .live_disabled(disabled),
    );
    view! {
        <div id="direct" on:mount=crate::mark_ready>
            <button id="turn-off" type="button" on:click=move |_| set_off.set(true)>"Turn off"</button>
            <p id="off">{move || off.get().to_string()}</p>
            {save}
        </div>
    }
}
