//! An item that adds to its own list while the list is built.

use weave::{For, ForProps, ReadSignal, View, island, signal, view};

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
                    view! { <li>{row}</li> }
                }
            />
        </ul>
    }
}
