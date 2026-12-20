//! Islands exercising Weave v0.4 features: true hydration, `<Show>`,
//! keyed `<For>`, and cross-island `shared_signal`.

use weave::{
    DomElement, For, ForProps, ReadSignal, Show, ShowProps, View, island, on_cleanup,
    shared_signal, show, signal, view,
};

#[derive(Clone, PartialEq)]
struct Row {
    id: u32,
    label: &'static str,
}

#[cfg(target_arch = "wasm32")]
fn mark_hydrated(node: DomElement) {
    let _ = node.set_attribute("data-hydrated", "true");
}

#[cfg(not(target_arch = "wasm32"))]
fn mark_hydrated(_node: DomElement) {}

/// Exercises true hydration of an `<input>`, adjacent text markers, `<Show>`,
/// `show(...)`, and keyed `<For>`.
#[island]
pub fn HydrateLab() -> View {
    let (typed, set_typed) = signal(String::from("initial"));
    let (count, set_count) = signal(0_i32);

    let (open, set_open) = signal(true);
    let (show_clicks, set_show_clicks) = signal(0_u32);
    let (show_cleanups, set_show_cleanups) = signal(0_u32);

    let (items, set_items) = signal(vec![
        Row {
            id: 1,
            label: "Alpha",
        },
        Row {
            id: 2,
            label: "Beta",
        },
        Row {
            id: 3,
            label: "Gamma",
        },
    ]);
    let (for_cleanups, set_for_cleanups) = signal(0_u32);

    let dynamic_show = show(
        move || open.get(),
        move || {
            on_cleanup(move || set_show_cleanups.update(|n| *n += 1));
            view! {
                <div id="show-then">
                    <button id="show-action" type="button" on:click=move |_| set_show_clicks.update(|n| *n += 1)>
                        "Hit"
                    </button>
                </div>
            }
        },
        move || {
            on_cleanup(move || set_show_cleanups.update(|n| *n += 1));
            view! { <div id="show-fallback">"Fallback"</div> }
        },
    );

    view! {
        <section id="hydrate-root" on:mount=mark_hydrated>
            <input
                id="hydrate-input"
                type="text"
                value="initial"
                on:input=move |event| set_typed.set(event.target_value().unwrap_or_default())
            />
            <p id="hydrate-echo">{typed}</p>
            <button id="hydrate-bump" type="button" on:click=move |_| set_count.update(|n| *n += 1)>
                "Count: " {count}
            </button>

            <div id="show-section">
                <button id="show-toggle" type="button" on:click=move |_| set_open.update(|v| *v = !*v)>
                    "Toggle"
                </button>
                {dynamic_show}
                <Show when=move || open.get() fallback=move || view! { <span id="comp-fallback">"off"</span> }>
                    <span id="comp-then">"on"</span>
                </Show>
                <span id="show-clicks">{show_clicks}</span>
                <span id="show-cleanups">{show_cleanups}</span>
            </div>

            <div id="for-section">
                <button id="for-add" type="button" on:click=move |_| set_items.update(|list| {
                    list.push(Row { id: 4, label: "Delta" });
                })>
                    "Add"
                </button>
                <button id="for-reverse" type="button" on:click=move |_| set_items.update(|list| {
                    list.reverse();
                })>
                    "Reverse"
                </button>
                <button id="for-remove" type="button" on:click=move |_| set_items.update(|list| {
                    list.retain(|row| row.id != 2);
                })>
                    "Remove Beta"
                </button>
                <ul id="for-list">
                    <For
                        each=move || items.get()
                        key=|row: &Row| row.id
                        children=move |row: ReadSignal<Row>| {
                            on_cleanup(move || set_for_cleanups.update(|n| *n += 1));
                            // The key is the `id`, so it never changes.
                            let id = row.with(|row| row.id);
                            view! { <li data-id=id.to_string()>{move || row.with(|row| row.label)}</li> }
                        }
                    />
                </ul>
                <span id="for-cleanups">{for_cleanups}</span>
            </div>
        </section>
    }
}

/// First of two separate islands sharing state via `shared_signal`.
#[island]
pub fn SharedSender() -> View {
    let (count, set_count) = shared_signal("v04-shared-counter", || 0_i32);
    view! {
        <div id="shared-sender">
            <button id="shared-inc" type="button" on:click=move |_| set_count.update(|n| *n += 1)>
                "Inc"
            </button>
            <span id="sender-val">{count}</span>
        </div>
    }
}

/// Second separate island reading the same `shared_signal`.
#[island]
pub fn SharedReceiver() -> View {
    let (count, _) = shared_signal("v04-shared-counter", || 0_i32);
    view! {
        <div id="shared-receiver">
            <span id="receiver-val">{count}</span>
        </div>
    }
}
