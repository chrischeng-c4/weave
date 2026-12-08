//! A button that counts its clicks.

use weave::{View, island, signal, view};

#[island]
pub fn Counter(initial: i32) -> View {
    let (count, set_count) = signal(initial);
    view! {
        <button id="counter" on:click=move |_| set_count.update(|count| *count += 1)>
            "Count: " {count}
        </button>
    }
}
