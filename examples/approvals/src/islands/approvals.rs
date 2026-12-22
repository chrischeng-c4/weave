//! The list to approve. `session.rs` has the loads and the writes.

use std::rc::Rc;

use weave::{For, ForProps, ReadSignal, View, island, show, view};

use crate::api::{Account, Api, Item, Status};
use crate::session::{Dialog, Part, Session, SignIn, notes, sign_in};

/// Runs after the island has its listeners, and only in the browser.
fn mark_ready(node: weave::DomElement) {
    #[cfg(target_arch = "wasm32")]
    let _ = node.set_attribute("data-hydrated", "true");
    #[cfg(not(target_arch = "wasm32"))]
    let _ = node;
}

/// Opens the dialog above the page: the focus stays in it, and Escape closes it.
fn open_modal(node: weave::DomElement) {
    #[cfg(target_arch = "wasm32")]
    {
        use wasm_bindgen::JsCast;
        if let Some(dialog) = node.dyn_ref::<web_sys::HtmlDialogElement>() {
            let _ = dialog.show_modal();
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    let _ = node;
}

/// Whether the pointer is on the notice now.
fn pointer_on_notice() -> bool {
    #[cfg(target_arch = "wasm32")]
    {
        let document = web_sys::window().and_then(|window| window.document());
        document.is_some_and(|document| {
            matches!(document.query_selector("#notice:hover"), Ok(Some(_)))
        })
    }
    #[cfg(not(target_arch = "wasm32"))]
    false
}

/// The `pointerType` of a pointer event: `mouse`, `pen` or `touch`.
fn pointer_type(event: &weave::Event) -> String {
    #[cfg(target_arch = "wasm32")]
    {
        use wasm_bindgen::JsCast;
        let pointer = event.raw().dyn_ref::<web_sys::PointerEvent>();
        pointer.map_or_else(String::new, web_sys::PointerEvent::pointer_type)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = event;
        String::new()
    }
}

/// The part as a list, for a `<For>` that builds it again for each number.
fn one<T: Copy + 'static>(part: ReadSignal<Option<Part<T>>>) -> Vec<Part<T>> {
    part.get().into_iter().collect()
}

#[island]
pub fn Approvals() -> View {
    let sign_in = sign_in(Api::http(), Rc::new(pointer_on_notice));
    view! {
        <section id="approvals" on:mount=mark_ready>
            {show(
                move || sign_in.account().get().is_none(),
                move || entrance(sign_in),
                (),
            )}
            // Not a `show()`: from one account to another, "signed in" stays
            // true, and the old view would read a session that is gone.
            <For
                each=move || one(sign_in.session())
                key=|session: &Part<Session>| session.number
                children=move |session: ReadSignal<Part<Session>>| {
                    signed_in(session.with(|session| **session), sign_in)
                }
            />
        </section>
    }
}

fn entrance(sign_in: SignIn) -> View {
    let buttons: Vec<View> = Account::ALL
        .into_iter()
        .map(|account| {
            view! {
                <button class="enter" type="button" on:click=move |_| sign_in.enter(account)>
                    "Sign in as " {account.name()}
                </button>
            }
        })
        .collect();
    view! {
        <p id="refused" role="status">
            {move || if sign_in.was_refused().get() {
                "The server does not know this login any more. Sign in again."
            } else {
                ""
            }}
        </p>
        {buttons}
    }
}

fn signed_in(session: Session, sign_in: SignIn) -> View {
    let account = session.account();
    let other = Account::ALL.into_iter().find(|one| *one != account);
    let change = other.map(|other| {
        view! {
            <button id="change" type="button" on:click=move |_| sign_in.enter(other)>
                "Change to " {other.name()}
            </button>
        }
    });
    let (items, detail) = (session.items(), session.detail());
    view! {
        <div class="session" on:pointerdown=move |event| session.pointer(&pointer_type(&event))>
            <p>
                "Signed in as " <strong id="account">{account.name()}</strong> " "
                <button id="leave" type="button" on:click=move |_| sign_in.leave()>"Sign out"</button>
                " " {change}
            </p>
            // The element stays, so that a screen reader reads each new text.
            <div
                id="notice"
                class="notice"
                role="status"
                on:pointerenter=move |event| session.hold_notice(&pointer_type(&event))
                on:pointerleave=move |_| session.release_notice()
            >
                {show(
                    move || session.notice().get().is_some(),
                    move || view! { <p>{move || session.notice().get().unwrap_or_default()}</p> },
                    (),
                )}
            </div>
            <label>
                "Filter: "
                <input id="filter" type="search" on:input=move |event| {
                    session.filter(&event.target_value().unwrap_or_default());
                }/>
            </label>
            <p id="list-state" role="status">
                {move || match (items.running().get(), items.error().get()) {
                    (true, _) => "Loading…",
                    (false, Some(_)) => "The list did not load.",
                    (false, None) => "",
                }}
            </p>
            {show(
                move || items.error().get().is_some() && !items.running().get(),
                move || view! {
                    <button id="again" type="button" on:click=move |_| items.reload()>"Try again"</button>
                },
                (),
            )}
            <ul id="items">
                <For
                    each=move || session.shown()
                    key=|item: &Item| item.id
                    children=move |item: ReadSignal<Item>| line(item, session)
                />
            </ul>
            {show(
                move || session.selected().get().is_some(),
                move || view! {
                    <article id="detail">
                        <p id="detail-state" role="status">
                            {move || match (detail.running().get(), detail.error().get()) {
                                (true, _) => "Loading…",
                                (false, Some(_)) => "This item did not load.",
                                (false, None) => "",
                            }}
                        </p>
                        {show(
                            move || detail.error().get().is_some() && !detail.running().get(),
                            move || view! {
                                <button id="detail-again" type="button" on:click=move |_| detail.reload()>
                                    "Try again"
                                </button>
                            },
                            (),
                        )}
                        {show(
                            move || detail.value().get().is_some(),
                            move || text(session),
                            (),
                        )}
                    </article>
                },
                (),
            )}
            <For
                each=move || one(session.dialog())
                key=|dialog: &Part<Dialog>| dialog.number
                children=move |dialog: ReadSignal<Part<Dialog>>| {
                    note(dialog.with(|dialog| **dialog), session)
                }
            />
        </div>
    }
}

fn line(item: ReadSignal<Item>, session: Session) -> View {
    let id = item.with(|item| item.id);
    let decide = move |class: &'static str, name: &'static str, status: Status| {
        view! {
            <button
                class=class
                type="button"
                aria-label=move || format!("{name} {}", item.with(|item| item.title.clone()))
                disabled=move || session.deciding(id).is_some()
                on:click=move |_| session.decide(item.get(), status)
            >
                {name}
            </button>
        }
    };
    view! {
        <li data-id=id.to_string()>
            <button
                class="title"
                type="button"
                aria-pressed=move || session.selected().get() == Some(id)
                on:click=move |_| session.select(id)
            >
                {move || item.with(|item| item.title.clone())}
            </button>
            <span class="status">
                {move || match session.deciding(id) {
                    Some(_) => "sending…",
                    None => item.with(|item| item.status.label()),
                }}
            </span>
            {decide("approve", "Approve", Status::Approved)}
            {decide("decline", "Decline", Status::Declined)}
        </li>
    }
}

/// The text of the selected item.
fn text(session: Session) -> View {
    let detail = session.detail().value();
    let read = move |f: fn(&crate::api::Detail) -> String| {
        move || detail.with(|detail| detail.as_ref().map(f).unwrap_or_default())
    };
    view! {
        <h2>{read(|detail| detail.title.clone())}</h2>
        <p id="reason">{read(|detail| detail.reason.clone())}</p>
        <p id="notes">{read(notes)}</p>
        <button id="add-note" type="button" on:click=move |_| {
            if let Some(id) = session.selected().get() {
                session.open_note(id);
            }
        }>
            "Add a note"
        </button>
    }
}

fn note(dialog: Dialog, session: Session) -> View {
    view! {
        <dialog
            id="note"
            aria-labelledby="note-title"
            on:mount=open_modal
            on:close=move |_| session.close_note()
        >
            <h2 id="note-title">"Add a note"</h2>
            <label>
                "Note"
                <textarea id="note-text" maxlength="200" on:input=move |event| {
                    dialog.write(&event.target_value().unwrap_or_default());
                }></textarea>
            </label>
            <p class="problem" role="alert">{move || dialog.problem().unwrap_or_default()}</p>
            // The item behind the dialog then shows whether the note is there.
            {show(
                move || dialog.unsure(),
                move || view! {
                    <button id="note-check" type="button" on:click=move |_| dialog.check()>
                        "Load the item again"
                    </button>
                    <p id="note-state" role="status">
                        {move || dialog.check_state().unwrap_or_default()}
                    </p>
                },
                (),
            )}
            <button id="save" type="button" disabled=move || dialog.saving().get() on:click=move |_| {
                dialog.save();
            }>
                {move || if dialog.saving().get() { "Saving…" } else { "Save" }}
            </button>
            " "
            <button id="close" type="button" on:click=move |_| session.close_note()>"Close"</button>
        </dialog>
    }
}
