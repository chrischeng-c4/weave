//! A load in an island, with calls that the buttons answer (ADR 0028).

use std::cell::RefCell;
use std::rc::Rc;

use weave::testing::Calls;
use weave::{Cancel, View, island, load, signal, view};

use crate::mark_ready;

/// What the fetch of the load does with its cancel signal: it takes the signal
/// of the first item and writes into `#aborted` whether it is aborted when the
/// cancel runs. The signals of the other items are first asked for later.
fn watch(item: u32, cancel: &Cancel) {
    #[cfg(target_arch = "wasm32")]
    if item == 1 {
        let signal = cancel.abort_signal();
        cancel.on_cancel(move || {
            let out = web_sys::window()
                .and_then(|window| window.document())
                .and_then(|document| document.get_element_by_id("aborted"));
            if let Some(out) = out {
                out.set_text_content(Some(&signal.aborted().to_string()));
            }
        });
    }
    #[cfg(not(target_arch = "wasm32"))]
    let _ = (item, cancel);
}

/// Whether the signal of each cancel is aborted.
fn aborted(cancels: &[Cancel]) -> String {
    #[cfg(target_arch = "wasm32")]
    return cancels
        .iter()
        .map(|cancel| cancel.abort_signal().aborted().to_string())
        .collect::<Vec<_>>()
        .join(",");
    #[cfg(not(target_arch = "wasm32"))]
    return cancels.len().to_string();
}

/// The load of item 1. With `mount`, `on:mount` sets the key, as for a login
/// that only the browser knows.
#[island]
pub fn Loads(mount: bool) -> View {
    let (selected, select) = signal((!mount).then_some(1u32));
    let (asked, set_asked) = signal(String::new());
    let calls = Calls::<u32, Result<String, String>>::new();
    let cancels = Rc::<RefCell<Vec<Cancel>>>::default();
    let (function, seen) = (calls.function(), Rc::clone(&cancels));
    let item = load(
        move || selected.get(),
        move |key, cancel: Cancel| {
            seen.borrow_mut().push(cancel.clone());
            watch(key, &cancel);
            function(key, cancel)
        },
    );
    view! {
        <section id="loads" on:mount=move |node| {
            mark_ready(node);
            if mount {
                select.set(Some(1));
            }
        }>
            <p id="value">{move || item.value().get().unwrap_or_default()}</p>
            <p id="error">{move || format!("{:?}", item.error().get())}</p>
            <p id="running">{move || item.running().get().to_string()}</p>
            <p id="asked">{asked}</p>
            <button id="answer" type="button" on:click=move |_| {
                if let Some(call) = calls.next() {
                    let text = format!("item {}", call.input);
                    call.answer(Ok(text));
                }
            }>
                "Answer"
            </button>
            <button id="next" type="button" on:click=move |_| {
                select.update(|item| *item = item.map(|item| item + 1));
            }>
                "Next"
            </button>
            <button id="ask" type="button" on:click=move |_| {
                set_asked.set(aborted(&cancels.borrow()));
            }>
                "Ask"
            </button>
        </section>
    }
}
