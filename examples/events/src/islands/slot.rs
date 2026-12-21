//! An island that keeps an `event_source` in a `scope_slot` (ADR 0028).
//!
//! The source is made in an event handler, so only the slot can end it: the
//! server sees the connection end.

use weave::{View, event_source, island, view};
use weave_reactive::scope_slot;

use crate::mark_ready;

#[island]
pub fn Slot(url: String) -> View {
    let slot = scope_slot();
    view! {
        <p>
            <button id="open" type="button" on:mount=mark_ready
                on:click=move |_| { slot.enter(|| { let _ = event_source(&url); }); }>
                "Open"
            </button>
            <button id="close" type="button" on:click=move |_| slot.clear()>"Close"</button>
        </p>
    }
}
