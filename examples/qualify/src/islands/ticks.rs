//! The number of the event stream, and whether "back" kept the page (M3).

use weave::{View, WriteSignal, event_source, island, signal, view};

/// Says "loaded again" for a page that "back" loaded, and "kept" for one that
/// the browser shows again from its back/forward cache.
#[cfg(target_arch = "wasm32")]
fn watch_history(set_how: WriteSignal<&'static str>) {
    use wasm_bindgen::{JsCast, closure::Closure};

    let Some(window) = web_sys::window() else {
        return;
    };
    let entry = window
        .performance()
        .map(|performance| performance.get_entries_by_type("navigation").get(0));
    let kind = entry.and_then(|entry| js_sys::Reflect::get(&entry, &"type".into()).ok());
    if kind.and_then(|kind| kind.as_string()).as_deref() == Some("back_forward") {
        set_how.set("loaded again");
    }
    let shown = Closure::<dyn FnMut(web_sys::PageTransitionEvent)>::new(
        move |event: web_sys::PageTransitionEvent| {
            if event.persisted() {
                set_how.set("kept");
            }
        },
    );
    // The listener stays as long as the page: this island is never removed.
    let _ = window.add_event_listener_with_callback("pageshow", shown.as_ref().unchecked_ref());
    shown.forget();
}

#[cfg(not(target_arch = "wasm32"))]
fn watch_history(_set_how: WriteSignal<&'static str>) {}

#[island]
pub fn Ticks() -> View {
    // The page counts the events, so the number goes on after a new connection
    // and after a restart of the server.
    let (ticks, set_ticks) = signal(0_u32);
    let (how, set_how) = signal("not left yet");
    let feed = event_source("/api/ticks").on("message", move |_| {
        set_ticks.update(|ticks| *ticks += 1);
    });
    view! {
        <section on:mount=move |_| watch_history(set_how)>
            <p>"Number: " <b id="ticks">{ticks}</b></p>
            <p>"After \"back\": " <b id="how">{how}</b></p>
            <button id="stop" type="button" on:click=move |_| feed.close()>"Stop the stream"</button>
        </section>
    }
}
