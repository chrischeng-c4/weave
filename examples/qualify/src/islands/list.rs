//! A list that changes its order while the user types in it (M2, M4).

use std::time::Duration;

use weave::{Event, For, ForProps, ReadSignal, View, interval, island, signal, view};

weave::styles!(style, "list.css");

/// Whether the event is an Enter that no input method takes. Both conditions
/// are needed: with the old order of WebKit, the Enter that ends a composition
/// comes after `compositionend`, and only its `keyCode` 229 shows it.
#[cfg(target_arch = "wasm32")]
fn enter_outside_a_composition(event: &Event) -> bool {
    use wasm_bindgen::JsCast;
    event
        .raw()
        .dyn_ref::<web_sys::KeyboardEvent>()
        .is_some_and(|key| key.key() == "Enter" && !key.is_composing() && key.key_code() != 229)
}

#[cfg(not(target_arch = "wasm32"))]
fn enter_outside_a_composition(_event: &Event) -> bool {
    false
}

#[island]
pub fn List() -> View {
    let (status, set_status) = signal("loading");
    let (rows, set_rows) = signal((1..=4_u32).collect::<Vec<_>>());
    let (enters, set_enters) = signal(0_u32);
    // The last row moves to the front.
    interval(Duration::from_secs(2), move |_| {
        set_rows.update(|rows| rows.rotate_right(1));
    });
    view! {
        <section on:mount=move |_| set_status.set("ready")>
            <p id="status">{status}</p>
            <div id="box" class=[style::ok, "box"]>"This box is green"</div>
            <button id="add" type="button" on:click=move |_| set_rows.update(|rows| {
                let next = rows.iter().max().map_or(1, |last| last + 1);
                rows.push(next);
            })>
                "Add"
            </button>
            <p>"Enter outside a composition: " <b id="enters">{enters}</b></p>
            <ul id="rows" on:keydown=move |event| {
                if enter_outside_a_composition(&event) {
                    set_enters.update(|count| *count += 1);
                }
            }>
                <For
                    each=move || rows.get()
                    key=|id: &u32| *id
                    children=|id: ReadSignal<u32>| {
                        let id = id.get_untracked().to_string();
                        let name = format!("row-{id}");
                        view! {
                            <li data-id=id.clone()>
                                <label>"Row " {id} <input name=name autocomplete="off"/></label>
                            </li>
                        }
                    }
                />
            </ul>
        </section>
    }
}
