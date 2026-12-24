//! Files that an island sends and gets over HTTP (ADR 0030). The buttons send
//! the requests, and the page shows what came back.

use weave::http::{File, HttpError, Multipart, Request};
use weave::{Cancel, View, island, view, write};

use crate::mark_ready;

/// The file that the user chose.
#[cfg(target_arch = "wasm32")]
pub(crate) fn chosen() -> Option<File> {
    use wasm_bindgen::JsCast;
    let document = web_sys::window()?.document()?;
    let input = document.get_element_by_id("choose")?;
    let input: web_sys::HtmlInputElement = input.dyn_into().ok()?;
    input.files()?.get(0).map(File::from)
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn chosen() -> Option<File> {
    None
}

/// `button` is the id of the button that was clicked.
async fn ask(
    button: &'static str,
    path: String,
    progress: bool,
    cancel: Cancel,
) -> Result<String, HttpError> {
    let all: Vec<u8> = (0..=255).collect();
    let request = match button {
        "form" => Request::post(path)
            // The browser knows the boundary: this one is not sent.
            .header("Content-Type", "text/plain")
            .header("x-app", "yes")
            .multipart(
                Multipart::new()
                    .text("note", "茶\nだ")
                    .file("photo", File::new("tea.png", "image/PNG", all))
                    .text("note", "")
                    .file("photo", File::new("a\"b.txt", "", *b"x")),
            ),
        "chosen" => {
            let Some(file) = chosen() else {
                return Ok("nothing is chosen".to_owned());
            };
            let about = format!(
                "{} {} {}",
                file.file_name(),
                file.content_type(),
                file.size()
            );
            Request::put(path)
                .header("x-about", &about)
                .multipart(Multipart::new().file("photo", file))
        }
        _ => Request::get(path),
    };
    let answer = if progress {
        request.send_with_progress(&cancel).await?
    } else {
        request.send(&cancel).await?
    };
    let header = |name| answer.header(name).unwrap_or("-");
    let about = format!(
        "{} type={} disposition={} other={}",
        answer.status(),
        header("Content-Type"),
        header("content-disposition"),
        header("x-other"),
    );
    Ok(format!("{about} {:?}", answer.into_bytes()))
}

/// The requests go to `path`, with `send_with_progress` when `progress` is
/// set, and else with `send`.
#[island]
pub fn Files(path: String, progress: bool) -> View {
    let send = write(move |button, cancel| ask(button, path.clone(), progress, cancel));
    let buttons: Vec<View> = ["form", "chosen", "download"]
        .into_iter()
        .map(|id| {
            view! {
                <button id=id type="button" on:click=move |_| {
                    send.run(id);
                }>{id}</button>
            }
        })
        .collect();
    view! {
        <section id="files" on:mount=mark_ready>
            <input id="choose" type="file"/>
            {buttons}
            <button id="cancel" type="button" on:click=move |_| send.cancel()>"Cancel"</button>
            <p id="value">{move || send.value().get().unwrap_or_default()}</p>
            <p id="error">{move || format!("{:?}", send.error().get())}</p>
            <p id="running">{move || send.running().get().to_string()}</p>
        </section>
    }
}
