//! Interactive console island demonstrating True Hydration, `<Show>`, `<For>`,
//! cross-island `shared_signal`, Surface `WeaveHandler` events, and `#[server]` RPC.

use weave::{
    For, ForProps, ReadSignal, Show, ShowProps, View, island, shared_signal, signal, view,
};
use weave_surface::{
    ButtonAction, ButtonAppearance, ButtonOptions, ButtonSize, MaterialSymbol, button, on_event,
};

#[island]
pub fn ConsoleControls(initial_notes: Vec<String>) -> View {
    let (filter, set_filter) = shared_signal("console_filter", || String::from("all"));
    let (show_details, set_show_details) = signal(false);
    let (notes, set_notes) = signal(initial_notes);
    let (rpc_status, set_rpc_status) = signal(String::from("Idle"));
    let (draft, set_draft) = signal(String::new());

    let set_all = button(
        ButtonOptions::new(
            "filter-all",
            "All",
            ButtonAction::Command(on_event(move |_| set_filter.set(String::from("all")))),
        )
        .appearance(ButtonAppearance::Outlined)
        .size(ButtonSize::Small),
    );
    let set_critical = button(
        ButtonOptions::new(
            "filter-critical",
            "Critical",
            ButtonAction::Command(on_event(move |_| set_filter.set(String::from("critical")))),
        )
        .appearance(ButtonAppearance::Tonal)
        .size(ButtonSize::Small),
    );
    let toggle_details = button(
        ButtonOptions::new(
            "toggle-details",
            "Toggle details",
            ButtonAction::Command(on_event(move |_| {
                set_show_details.update(|open| *open = !*open);
            })),
        )
        .appearance(ButtonAppearance::Outlined)
        .size(ButtonSize::Small)
        .leading_icon(MaterialSymbol::Info),
    );
    let save_note = button(
        ButtonOptions::new(
            "rpc-add-note",
            "Add server note",
            ButtonAction::Command(on_event(move |_| {
                let text = draft.get();
                let note = if text.trim().is_empty() {
                    String::from("critical: Live server ping")
                } else {
                    text
                };
                set_rpc_status.set(String::from("Saving..."));
                #[cfg(target_arch = "wasm32")]
                {
                    wasm_bindgen_futures::spawn_local(async move {
                        match crate::api::add_note(note).await {
                            Ok(updated) => {
                                set_notes.set(updated);
                                set_draft.set(String::new());
                                set_rpc_status.set(String::from("Saved via #[server]"));
                            }
                            Err(err) => {
                                set_rpc_status.set(format!("Error: {}", err.message()));
                            }
                        }
                    });
                }
                #[cfg(not(target_arch = "wasm32"))]
                {
                    let _ = (note, set_draft, set_notes, set_rpc_status);
                }
            })),
        )
        .appearance(ButtonAppearance::Filled)
        .size(ButtonSize::Small)
        .leading_icon(MaterialSymbol::Add),
    );

    view! {
        <div
            id="island-controls-root"
            class="island-panel"
            on:mount=move |el| {
                #[cfg(target_arch = "wasm32")]
                {
                    let _ = el.set_attribute("data-hydrated", "true");
                }
                #[cfg(not(target_arch = "wasm32"))]
                let _ = el;
            }
        >
            <div class="island-toolbar">
                {set_all}
                {set_critical}
                {toggle_details}
            </div>
            <Show
                when=show_details
                fallback=|| view! { <p id="details-hidden" class="island-muted">"Details are collapsed."</p> }
            >
                <p id="details-visible" class="island-details">
                    "Reactive details panel rendered via <Show>."
                </p>
            </Show>
            <div class="island-rpc-row">
                <label class="island-label" for="rpc-note-input">"New server note"</label>
                <input
                    id="rpc-note-input"
                    class="island-input"
                    type="text"
                    placeholder="critical: Deploy complete"
                    on:input=move |ev| {
                        if let Some(val) = ev.target_value() {
                            set_draft.set(val);
                        }
                    }
                />
                {save_note}
                <span id="rpc-status" role="status">{rpc_status}</span>
            </div>
            <ul id="notes-list" class="island-notes">
                <For
                    each=move || {
                        let active = filter.get();
                        notes
                            .get()
                            .into_iter()
                            .filter(|item| active == "all" || item.starts_with(&active))
                            .collect::<Vec<_>>()
                    }
                    key=|item: &String| item.clone()
                    children=|item: ReadSignal<String>| view! { <li class="island-note-item">{item}</li> }
                />
            </ul>
        </div>
    }
}
