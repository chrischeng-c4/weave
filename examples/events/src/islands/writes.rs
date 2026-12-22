//! A write for each card of a list with a filter, with calls that the buttons
//! answer (ADR 0028, decision 23).

use weave::testing::Calls;
use weave::{Failure, For, ForProps, ReadSignal, View, island, signal, view, write_each};

use crate::mark_ready;

/// Two cards. `on_done` belongs to the island, so it also hears of a card that
/// the filter took away.
#[island]
pub fn Writes() -> View {
    let (cards, set_cards) = signal(vec![1u32, 2]);
    let (message, set_message) = signal(String::new());
    let calls = Calls::<u32, Result<(), String>>::new();
    let decide =
        write_each(|card: &u32| *card, calls.function()).on_done(move |card, result| {
            set_message.update(|message| {
                message.push_str(&match result {
                    Ok(()) => format!("card {card} is done;"),
                    Err(Failure::Failed(error)) => format!("card {card}: {error};"),
                    Err(Failure::TimedOut) => format!("card {card}: no answer;"),
                });
            });
        });
    let fail = calls.clone();
    view! {
        <section id="writes" on:mount=mark_ready>
            <p id="message">{message}</p>
            <ul>
                <For
                    each=move || cards.get()
                    key=|card: &u32| *card
                    children=move |card: ReadSignal<u32>| {
                        // The value is the key, so it never changes.
                        let card = card.get_untracked();
                        view! {
                            <li id=format!("card-{card}")>
                                <button
                                    id=format!("run-{card}")
                                    type="button"
                                    on:click=move |_| {
                                        decide.run(card);
                                    }
                                >
                                    "Approve"
                                </button>
                                <span id=format!("state-{card}")>
                                    {move || if decide.running(&card).is_some() {
                                        "sending"
                                    } else {
                                        "idle"
                                    }}
                                </span>
                            </li>
                        }
                    }
                />
            </ul>
            <button id="filter" type="button" on:click=move |_| {
                set_cards.update(|cards| cards.retain(|card| *card != 1));
            }>
                "Filter"
            </button>
            <button id="fail" type="button" on:click=move |_| {
                if let Some(call) = fail.next() {
                    call.answer(Err("refused".to_owned()));
                }
            }>
                "Fail"
            </button>
            <button id="accept" type="button" on:click=move |_| {
                if let Some(call) = calls.next() {
                    call.answer(Ok(()));
                }
            }>
                "Accept"
            </button>
        </section>
    }
}
