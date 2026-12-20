//! A keyed list with one source for each item.

use weave::{For, ForProps, ReadSignal, View, event_source, island, signal, view};

#[island]
pub fn Rows(url: String) -> View {
    let (rows, set_rows) = signal(vec![1u32, 2, 3]);
    view! {
        <button id="remove" on:click=move |_| set_rows.update(|rows| rows.retain(|row| *row != 2))>
            "Remove 2"
        </button>
        <ul>
            <For
                each=move || rows.get()
                key=|row: &u32| *row
                children=move |row: ReadSignal<u32>| {
                    // The value is the key, so it never changes.
                    let row = row.get_untracked();
                    let (last, set_last) = signal(String::new());
                    event_source(&format!("{url}?row={row}"))
                        .on("message", move |event| set_last.set(event.data().to_owned()));
                    view! { <li id=format!("row-{row}")>{last}</li> }
                }
            />
        </ul>
    }
}
