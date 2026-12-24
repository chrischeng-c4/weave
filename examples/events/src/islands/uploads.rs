//! The progress of an upload (ADR 0030, decisions 11 to 17). The write is in a
//! slot, as in a dialog, and the island shows what its signals said.

use weave::http::{File, HttpError, Multipart, Request};
use weave::{Cancel, Progress, View, effect, island, scope_slot, signal, view, write};

use super::files::chosen;
use crate::mark_ready;

/// Sends the file that the user chose, or a small one. `button` is the id of
/// the button that was clicked.
async fn upload(button: &'static str, path: String, cancel: Cancel) -> Result<u16, HttpError> {
    let file = chosen().unwrap_or_else(|| File::new("tea.txt", "text/plain", *b"tea"));
    let form = Multipart::new().file("photo", file);
    let answer = match button {
        "send" => Request::post(path).multipart(form).send(&cancel).await?,
        "get" => Request::get(path).send_with_progress(&cancel).await?,
        _ => {
            let request = Request::post(path).multipart(form);
            request.send_with_progress(&cancel).await?
        }
    };
    Ok(answer.status())
}

/// The requests go to `path`. `#state` has the signals of the last write, and
/// `#seen` has each progress as a list of JSON.
#[island]
pub fn Uploads(path: String) -> View {
    let (state, set_state) = signal(String::new());
    let (seen, set_seen) = signal(Vec::<Progress>::new());
    let slot = scope_slot();
    let start = move |button: &'static str| {
        let path = path.clone();
        set_seen.set(Vec::new());
        slot.enter(move || {
            let send = write(move |button, cancel| upload(button, path.clone(), cancel));
            effect(move || {
                set_state.set(format!(
                    "{} {:?} {:?} {:?}",
                    send.running().get(),
                    send.progress().get().map(|now| (now.sent, now.total)),
                    send.value().get(),
                    send.error().get(),
                ));
            });
            effect(move || {
                if let Some(now) = send.progress().get() {
                    set_seen.update(|seen| seen.push(now));
                    // The browser calls this from its event.
                    if button == "stop" {
                        send.cancel();
                    }
                }
            });
            send.run(button);
        });
    };
    let buttons: Vec<View> = ["upload", "send", "get", "stop"]
        .into_iter()
        .map(|id| {
            let start = start.clone();
            view! { <button id=id type="button" on:click=move |_| start(id)>{id}</button> }
        })
        .collect();
    view! {
        <section id="uploads" on:mount=mark_ready>
            <input id="choose" type="file"/>
            {buttons}
            <button id="close" type="button" on:click=move |_| slot.clear()>"Close"</button>
            <p id="state">{state}</p>
            <p id="seen">{move || {
                let seen = seen.get();
                let pairs: Vec<_> = seen.iter().map(|now| [now.sent, now.total]).collect();
                format!("{pairs:?}")
            }}</p>
        </section>
    }
}
