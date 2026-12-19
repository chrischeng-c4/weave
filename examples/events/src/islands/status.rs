//! An island whose text, class and `<Show>` branch follow `state()`.

use weave::{Show, ShowProps, SourceState, View, event_source, island, show, signal, view};

/// `act` says what the `on:mount` hook does with the source: it runs after the
/// hydration and before a later task of the browser.
fn part(url: &str, act: String, set_shown: weave::WriteSignal<bool>) -> View {
    let feed = event_source(url);
    let state = feed.state();
    view! {
        <div id="part" on:mount=move |_| match act.as_str() {
            "close" => feed.close(),
            "reopen" => feed.reopen(),
            "unmount" => set_shown.set(false),
            _ => {}
        }>
            <p id="text" class={move || format!("{:?}", state.get())}>
                {move || format!("{:?}", state.get())}
            </p>
            <Show
                when=move || state.get() == SourceState::Closed
                fallback=move || view! { <em id="waiting">"waiting"</em> }
            >
                <b id="gave-up">"gave up"</b>
            </Show>
        </div>
    }
}

#[island]
pub fn Status(url: String, act: String) -> View {
    let (shown, set_shown) = signal(true);
    view! {
        <section>
            {show(
                move || shown.get(),
                move || part(&url, act.clone(), set_shown),
                view! { <p id="hidden">"No source"</p> },
            )}
        </section>
    }
}
