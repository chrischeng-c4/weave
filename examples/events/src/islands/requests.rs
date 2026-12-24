//! Requests of an island to an API (ADR 0028, decisions 53 and 54). The
//! buttons send them, and the page shows what came back.

use serde::{Deserialize, Serialize};
use weave::http::{HttpError, Request, Response};
use weave::{Cancel, View, Write, island, load, signal, view, write};

use crate::api::double;
use crate::mark_ready;

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Order {
    name: String,
    count: u32,
}

/// `button` is the id of the button that was clicked.
async fn ask(
    button: &'static str,
    path: String,
    progress: bool,
    cancel: Cancel,
) -> Result<String, HttpError> {
    let order = Order {
        name: "茶".to_owned(),
        count: 2,
    };
    let request = match button {
        "post" | "decode" | "typed" | "late" => Request::post(path).json(&order),
        "put" => Request::put(path).json(&order),
        "patch" => Request::patch(path).json(&order),
        "delete" => Request::delete(path),
        "body" => Request::get(path).json(&order),
        "invalid" => Request::get(path).header("not valid", "x"),
        _ => Request::get(path),
    };
    let request = request.header("x-app", "no").header("x-app", "yes");
    let request = match button {
        "typed" => request.header("content-type", "application/vnd.app+json"),
        _ => request,
    };
    let answer: Response = if progress {
        request.send_with_progress(&cancel).await?
    } else {
        request.send(&cancel).await?
    };
    if button == "decode" {
        return answer
            .json::<Order>()
            .map(|order| format!("{} {}", order.count, order.name));
    }
    Ok(format!("{} {}", answer.status(), answer.text()))
}

/// The requests go to `path`, with `send_with_progress` when `progress` is
/// set, and else with `send`. The load and the server function start with
/// their buttons.
#[island]
pub fn Requests(path: String, progress: bool) -> View {
    let (item, set_item) = signal(None::<u32>);
    let (number, set_number) = signal(None::<u32>);
    let to = path.clone();
    let (own, set_own) = signal(None::<Write<&'static str, String, HttpError>>);
    let send = write(move |button, cancel| {
        let to = to.clone();
        async move {
            // It cancels its own write, and then it still sends.
            if button == "late"
                && let Some(own) = own.get_untracked()
            {
                own.cancel();
            }
            // Two requests of one call: the first one ends.
            if button == "twice" {
                ask("get", "/api/empty".to_owned(), progress, cancel.clone()).await?;
            }
            ask(button, to, progress, cancel).await
        }
    });
    set_own.set(Some(send));
    let item_load = load(
        move || item.get(),
        move |item, cancel| ask("get", format!("{path}?item={item}"), progress, cancel),
    );
    let doubled = load(move || number.get(), |number, _| double(number));
    let button = move |id: &'static str| {
        view! {
            <button id=id type="button" on:click=move |_| {
                send.run(id);
            }>{id}</button>
        }
    };
    let buttons: Vec<View> = [
        "get", "post", "put", "patch", "delete", "decode", "typed", "invalid", "body", "late", "twice",
    ]
    .into_iter()
    .map(button)
    .collect();
    view! {
        <section id="requests" on:mount=mark_ready>
            {buttons}
            <button id="cancel" type="button" on:click=move |_| send.cancel()>"Cancel"</button>
            <button id="next" type="button" on:click=move |_| {
                set_item.update(|item| *item = Some(item.unwrap_or(0) + 1));
            }>
                "Next"
            </button>
            <button id="double" type="button" on:click=move |_| {
                set_number.update(|number| *number = Some(number.unwrap_or(0) + 1));
            }>
                "Double"
            </button>
            <button id="huge" type="button" on:click=move |_| {
                set_number.set(Some(u32::MAX));
            }>
                "Huge"
            </button>
            <p id="value">{move || send.value().get().unwrap_or_default()}</p>
            <p id="error">{move || format!("{:?}", send.error().get())}</p>
            <p id="running">{move || send.running().get().to_string()}</p>
            <p id="item">{move || format!("{:?} {:?}", item_load.value().get(), item_load.error().get())}</p>
            <p id="doubled">{move || format!("{:?} {:?}", doubled.value().get(), doubled.error().get())}</p>
        </section>
    }
}
