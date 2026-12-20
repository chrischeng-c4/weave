//! Controls that the island reads and writes: an SVG icon, a `<textarea>`, a
//! `<select>` and a button that a signal enables and disables.

use weave::{DomElement, View, asset, island, signal, view};

/// The sign for a browser test that the island has its listeners: an
/// `on:mount` hook runs after them, and only in the browser.
fn mark_ready(node: DomElement) {
    #[cfg(target_arch = "wasm32")]
    let _ = node.set_attribute("data-hydrated", "true");
    #[cfg(not(target_arch = "wasm32"))]
    let _ = node;
}

#[island]
pub fn Controls() -> View {
    let (note, set_note) = signal(String::new());
    let (choice, set_choice) = signal(String::from("a"));
    let (busy, set_busy) = signal(false);
    view! {
        <svg id="icon" width="48" height="48" viewBox="0 0 24 24">
            <circle cx="12" cy="12" r="10" fill="tomato"/>
            <foreignObject x="4" y="4" width="16" height="16">
                <p id="inside-foreign">"x"</p>
            </foreignObject>
        </svg>
        <p>
            <textarea id="note" on:input=move |event| set_note.set(event.target_value().unwrap_or_default())>
                "\r\nfirst line is empty"
            </textarea>
        </p>
        <p id="note-out">{note}</p>
        <p>
            <select id="choice" on:change=move |event| set_choice.set(event.target_value().unwrap_or_default())>
                <option value="a">"A"</option>
                <option value="b">"B"</option>
            </select>
        </p>
        <p id="choice-out">{choice}</p>
        <button id="toggle" aria-busy=busy disabled=busy on:mount=mark_ready on:click=move |_| set_busy.set(true)>
            "Work"
        </button>
        <button id="reset" on:click=move |_| set_busy.set(false)>"Reset"</button>
        // In an island, `asset` gives the plain name (ADR 0022).
        <p><a id="sheet" href=asset("/style.css")>"The style sheet"</a></p>
    }
}
