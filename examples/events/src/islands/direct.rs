//! Live values that `weave_surface::live` did not make (ADR 0032).

use weave::{View, island, signal, view};
use weave_surface::{
    ButtonAction, ButtonOptions, ProgressIndicatorOptions, TabItem, TabsOptions, TextFieldOptions,
    button, html::Live, live_tabs, on_event, progress_indicator, text_field,
};

/// `Live::new` in the browser. A signal is not `Send`, and the view of a page
/// must be, so the server has the fixed value.
fn direct<T: Clone + Send + Sync + 'static>(read: impl Fn() -> T + 'static) -> Live<T> {
    #[cfg(target_arch = "wasm32")]
    return Live::new(read);
    #[cfg(not(target_arch = "wasm32"))]
    return Live::fixed(read());
}

/// Nothing here calls `live` or `live_tabs`.
#[island]
pub fn Direct() -> View {
    let (off, set_off) = signal(false);
    let save = button(
        ButtonOptions::new("save", "Save", ButtonAction::Command(on_event(|_| {})))
            .live_disabled(direct(move || off.get())),
    );
    let progress = progress_indicator(
        ProgressIndicatorOptions::linear("progress", "Progress")
            .live_value(direct(move || if off.get() { 0.5 } else { 0.25 })),
    );
    let field = text_field(
        TextFieldOptions::new("name", "name", "Name")
            .autocomplete("username")
            .live_error(direct(move || off.get().then(|| "bad".to_owned()))),
    );
    view! {
        <div id="direct" on:mount=crate::mark_ready>
            <button id="turn-off" type="button" on:click=move |_| set_off.set(true)>"Turn off"</button>
            <p id="off">{move || off.get().to_string()}</p>
            {save}
            {progress}
            {field}
        </div>
    }
}

/// `live_tabs` follows any live value.
#[island]
pub fn DirectTabs() -> View {
    let (tab, set_tab) = signal(0_usize);
    let views = live_tabs(
        TabsOptions::new("views", "Views")
            .tab(TabItem::new("one", "One", view! { <p>"One"</p> }))
            .tab(TabItem::new("two", "Two", view! { <p>"Two"</p> })),
        direct(move || tab.get()),
    );
    view! {
        <div id="direct-tabs" on:mount=crate::mark_ready>
            <button id="second" type="button" on:click=move |_| set_tab.set(1)>"Second"</button>
            {views}
        </div>
    }
}
