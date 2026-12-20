//! An island whose classes come with the page, or later in the browser
//! (ADR 0023).

use weave::{Show, ShowFallback, ShowProps, View, island, signal, view};

weave::styles!(style, "styled.css");
weave::styles!(later, "later.css");

#[island]
pub fn Styled() -> View {
    let (on, set_on) = signal(false);
    view! {
        <button id="toggle" class=style::button on:click=move |_| set_on.set(true)>"Toggle"</button>
        <p id="state" class=move || if on.get() { later::active } else { style::idle }>"state"</p>
        <Show when=move || on.get() fallback=ShowFallback::new(|| ())>
            <p id="shown" class=[later::shown, "plain"]>"shown"</p>
        </Show>
    }
}
