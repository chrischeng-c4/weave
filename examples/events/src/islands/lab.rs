//! One island that does with `event_source` what the server says.
//!
//! The name of an event says what its handler does. Each handler writes a line
//! into `#log`, which is outside of the part that holds the source, so a test
//! still reads it after the source is gone.

use serde::Deserialize;
use weave::{
    SourceEvent, View, WriteSignal, effect, event_source, island, show, signal, view,
};

#[derive(Deserialize)]
struct Job {
    done: u32,
}

fn line(log: WriteSignal<String>, text: String) {
    log.update(|log| {
        log.push_str(&text);
        log.push(';');
    });
}

fn record(log: WriteSignal<String>, what: &'static str) -> impl FnMut(SourceEvent) + 'static {
    move |event| {
        line(
            log,
            format!("{what} id={} data={:?}", event.id(), event.data()),
        );
    }
}

fn record_gone(log: WriteSignal<String>) -> impl FnMut(SourceEvent) + 'static {
    record(log, "after-cleanup")
}

/// The part that owns the source. `show` builds it in a scope of its own.
fn source(
    url: &str,
    log: WriteSignal<String>,
    history: WriteSignal<String>,
    set_shown: WriteSignal<bool>,
) -> View {
    let feed = event_source(url)
        .on("message", record(log, "message"))
        .on("named", record(log, "named"))
        .on("error", record(log, "error"))
        .on("json", move |event| match event.json::<Job>() {
            Ok(job) => line(log, format!("job={}", job.done)),
            Err(_) => line(log, "bad-json".to_owned()),
        });
    // Each of these names has two handlers: the first one ends the connection
    // of the second one.
    let close = feed.clone();
    let reopen = feed.clone();
    let add = feed.clone();
    let gone = feed.clone();
    let feed = feed
        .on("close", {
            let mut record = record(log, "close");
            move |event| {
                record(event);
                close.close();
                close.close();
            }
        })
        .on("close", record(log, "after-close"))
        .on("reopen", {
            let mut record = record(log, "reopen");
            move |event| {
                record(event);
                reopen.reopen();
            }
        })
        .on("reopen", record(log, "after-reopen"))
        .on("unmount", {
            let mut record = record(log, "unmount");
            move |event| {
                set_shown.set(false);
                record(event);
                // The cleanup ran: these do nothing.
                gone.close();
                gone.reopen();
                let _ = gone.clone().on("late", record_gone(log));
            }
        })
        .on("unmount", record(log, "after-unmount"))
        .on("swap", {
            let mut record = record(log, "swap");
            move |event| {
                record(event);
                fire_before_swap();
            }
        })
        .on("swap", record(log, "after-swap"))
        .on("add", move |_| {
            let _ = add.clone().on("late", record(log, "late"));
        });
    let state = feed.state();
    // One line for each time that an effect of the state runs.
    effect(move || line(history, format!("{:?}", state.get())));
    let (close, reopen) = (feed.clone(), feed);
    view! {
        <div id="source">
            <p id="state">{move || format!("{:?}", state.get())}</p>
            <button id="close" on:click=move |_| close.close()>"Close"</button>
            <button id="reopen" on:click=move |_| reopen.reopen()>"Reopen"</button>
        </div>
    }
}

/// Unmounts the islands below `<main>`, as a form swap does.
fn fire_before_swap() {
    #[cfg(target_arch = "wasm32")]
    {
        let main = web_sys::window()
            .and_then(|window| window.document())
            .and_then(|document| document.query_selector("main").ok().flatten());
        let init = web_sys::EventInit::new();
        init.set_bubbles(true);
        if let (Some(main), Ok(event)) = (
            main,
            web_sys::Event::new_with_event_init_dict("weave:before-swap", &init),
        ) {
            let _ = main.dispatch_event(&event);
        }
    }
}

/// `url` is the event stream. `outside` is a second one, for a source that is
/// made in a listener and so has no scope.
#[island]
pub fn Lab(url: String, outside: String) -> View {
    let (log, set_log) = signal(String::new());
    let (history, set_history) = signal(String::new());
    let (shown, set_shown) = signal(true);
    view! {
        <section id="lab" on:mount=crate::mark_ready>
            <button id="toggle" on:click=move |_| set_shown.update(|shown| *shown = !*shown)>
                "Show or hide"
            </button>
            <button id="outside" on:click=move |_| {
                let _ = event_source(&outside).on("message", record(set_log, "outside"));
            }>
                "Outside"
            </button>
            {show(
                move || shown.get(),
                move || source(&url, set_log, set_history, set_shown),
                view! { <p id="hidden">"No source"</p> },
            )}
            <pre id="log">{log}</pre>
            <pre id="history">{history}</pre>
        </section>
    }
}
