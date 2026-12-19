//! An effect that makes a new source each time it runs.

use weave::{View, effect, event_source, island, signal, view};

#[island]
pub fn Channels(url: String) -> View {
    let (channel, set_channel) = signal(0u32);
    let (log, set_log) = signal(String::new());
    effect(move || {
        let number = channel.get();
        event_source(&format!("{url}?channel={number}")).on("message", move |event| {
            set_log.update(|log| log.push_str(&format!("{number}:{};", event.data())));
        });
    });
    view! {
        <button id="next" on:click=move |_| set_channel.update(|number| *number += 1)>"Next"</button>
        <pre id="log">{log}</pre>
    }
}
