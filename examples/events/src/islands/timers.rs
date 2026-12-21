//! Islands with timers, for the browser host of `weave-async` (ADR 0028).

use std::cell::RefCell;
use std::rc::Rc;
use std::task::Waker;
use std::time::Duration;

use weave::{View, WriteSignal, interval, island, show, signal, timeout, view};

use crate::mark_ready;

/// A timeout of 5 seconds, an interval of 2 seconds that can pause, and a part
/// with a timer of its own.
#[island]
pub fn Timers() -> View {
    let (done, set_done) = signal(false);
    let (ticks, set_ticks) = signal(0u32);
    let (part, set_part) = signal(false);
    timeout(Duration::from_secs(5), move |_| set_done.set(true));
    let every = interval(Duration::from_secs(2), move |_| {
        set_ticks.update(|ticks| *ticks += 1);
    });
    view! {
        <section id="timers" on:mount=mark_ready>
            <p id="done">{move || done.get().to_string()}</p>
            <p id="ticks">{move || ticks.get().to_string()}</p>
            <button id="pause" type="button" on:click=move |_| every.pause()>"Pause"</button>
            <button id="resume" type="button" on:click=move |_| every.resume()>"Resume"</button>
            <button id="part" type="button" on:click=move |_| set_part.update(|part| *part = !*part)>
                "Part"
            </button>
            {show(
                move || part.get(),
                || {
                    timeout(Duration::from_secs(1), |_| {});
                    view! { <p id="inner">"Part"</p> }
                },
                view! { <p id="no-part">"No part"</p> },
            )}
        </section>
    }
}

/// A timer of zero that sets itself again, and a button that must still work.
#[island]
pub fn Spin() -> View {
    let (spins, set_spins) = signal(0u32);
    let (clicks, set_clicks) = signal(0u32);
    let spin = timeout(Duration::ZERO, move |spin| {
        set_spins.update(|spins| *spins += 1);
        spin.restart();
    });
    spin.pause();
    view! {
        <section id="spin" on:mount=mark_ready>
            <p id="spins">{move || spins.get().to_string()}</p>
            <p id="clicks">{move || clicks.get().to_string()}</p>
            <button id="start" type="button" on:click=move |_| spin.resume()>"Start"</button>
            <button id="stop" type="button" on:click=move |_| spin.cancel()>"Stop"</button>
            <button id="click" type="button" on:click=move |_| {
                set_clicks.update(|clicks| *clicks += 1);
            }>
                "Click"
            </button>
        </section>
    }
}

/// A timeout of 30 days: more than `setTimeout` can take.
#[island]
pub fn Month() -> View {
    let (done, set_done) = signal(false);
    timeout(Duration::from_secs(30 * 24 * 60 * 60), move |_| {
        set_done.set(true);
    });
    view! {
        <p id="month" on:mount=mark_ready>{move || done.get().to_string()}</p>
    }
}

/// A timeout of one millisecond and a half.
#[island]
pub fn Short() -> View {
    let (done, set_done) = signal(false);
    timeout(Duration::from_micros(1500), move |_| set_done.set(true));
    view! {
        <p id="short" on:mount=mark_ready>{move || done.get().to_string()}</p>
    }
}

type Held = Rc<RefCell<Option<Waker>>>;

/// A future of the driver that waits one time. Only the test hooks of
/// `weave-async` can make one: `load` and `write` come later.
fn wait_once(state: WriteSignal<&'static str>, held: Held) {
    #[cfg(target_arch = "wasm32")]
    weave_async::hooks::spawn(std::future::poll_fn(move |cx| {
        if held.borrow().is_some() {
            state.set("woken");
            return std::task::Poll::Ready(());
        }
        *held.borrow_mut() = Some(cx.waker().clone());
        state.set("polled");
        std::task::Poll::Pending
    }));
    #[cfg(not(target_arch = "wasm32"))]
    let _ = (state, held);
}

/// A future and its waker.
#[island]
pub fn Wake() -> View {
    let (state, set_state) = signal("new");
    let held = Held::default();
    let waker = Rc::clone(&held);
    view! {
        <section id="wake" on:mount=mark_ready>
            <p id="state">{state}</p>
            <button id="spawn" type="button" on:click=move |_| {
                wait_once(set_state, Rc::clone(&held));
            }>
                "Spawn"
            </button>
            <button id="wake-up" type="button" on:click=move |_| {
                let waker = waker.borrow().clone();
                if let Some(waker) = waker {
                    waker.wake();
                }
            }>
                "Wake"
            </button>
        </section>
    }
}
