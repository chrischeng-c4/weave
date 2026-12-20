//! An island whose classes come with the page, or later in the browser
//! (ADR 0023).

use weave::{View, island, show, signal, view};

weave::styles!(style, "styled.css");
weave::styles!(later, "later.css");
weave::styles!(shown, "shown.css");

#[island]
pub fn Styled() -> View {
    let (on, set_on) = signal(false);
    view! {
        <button id="toggle" class=style::button on:mount=crate::mark_ready on:click=move |_| set_on.set(true)>"Toggle"</button>
        <p id="state" class=move || if on.get() { later::active } else { style::idle }>"state"</p>
        {show(
            move || on.get(),
            || view! { <p id="shown" class=[shown::shown, "plain"]>"shown"</p> },
            (),
        )}
    }
}
