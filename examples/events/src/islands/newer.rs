//! An island that shows whether a new version is there (ADR 0026), with a
//! part that comes and goes.

use weave::{View, island, new_version, show, signal, view};

/// The part that calls `new_version`. `show` builds it in a scope of its own.
fn state(id: String) -> View {
    let new = new_version();
    view! { <p id=id>{move || if new.get() { "new" } else { "same" }}</p> }
}

#[island]
pub fn Newer(id: String) -> View {
    let (shown, set_shown) = signal(true);
    let part = id.clone();
    view! {
        <section>
            <button id=format!("{id}-toggle") on:mount=crate::mark_ready on:click=move |_| set_shown.update(|on| *on = !*on)>
                "Show or hide"
            </button>
            {show(
                move || shown.get(),
                move || state(part.clone()),
                view! { <p>"hidden"</p> },
            )}
        </section>
    }
}
