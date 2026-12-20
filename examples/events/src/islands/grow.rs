//! An item that adds to its own list while the list is built.

use weave::{For, ForProps, ReadSignal, View, island, signal, view};

/// Notes on `<html>` each item that was built, over all builds of the island.
#[cfg(target_arch = "wasm32")]
fn built(row: u32) {
    let root = web_sys::window()
        .and_then(|window| window.document())
        .and_then(|document| document.document_element());
    if let Some(root) = root {
        let seen = root.get_attribute("data-built").unwrap_or_default();
        let _ = root.set_attribute("data-built", &format!("{seen}{row};"));
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn built(_row: u32) {}

#[island]
pub fn Grow() -> View {
    let (rows, set_rows) = signal(vec![1u32]);
    view! {
        <ul id="grow">
            <For
                each=move || rows.get()
                key=|row: &u32| *row
                children=move |row: ReadSignal<u32>| {
                    if rows.with_untracked(Vec::len) == 1 {
                        set_rows.update(|rows| rows.push(2));
                    }
                    built(row.get_untracked());
                    view! { <li>{row}</li> }
                }
            />
        </ul>
        <p id="grow-end">"end"</p>
    }
}
