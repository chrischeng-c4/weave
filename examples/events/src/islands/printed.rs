//! A list that the browser writes as HTML with `render`.

use std::cell::Cell;
use std::rc::Rc;

use weave::{For, ForProps, ReadSignal, View, island, render, signal, view};

#[island]
pub fn Printed() -> View {
    let (html, set_html) = signal(String::new());
    let (seen, set_seen) = signal(String::new());
    let kept: Rc<Cell<Option<ReadSignal<u32>>>> = Rc::default();
    let in_item = Rc::clone(&kept);
    view! {
        <button id="print" type="button" on:click=move |_| {
            let in_item = Rc::clone(&in_item);
            let list = view! {
                <For
                    each=|| vec![5u32]
                    key=|n: &u32| *n
                    children=move |n: ReadSignal<u32>| {
                        in_item.set(Some(n));
                        view! { <b>{n}</b> }
                    }
                />
            };
            set_html.set(render(list).html);
        }>
            "print"
        </button>
        // The signal of the printed item has ended, so this panics.
        <button id="stale" type="button" on:click=move |_| {
            if let Some(n) = kept.get() {
                set_seen.set(n.get_untracked().to_string());
            }
        }>
            "stale"
        </button>
        <p id="printed">{html}</p>
        <p id="stale-seen">{seen}</p>
    }
}
