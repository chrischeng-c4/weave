//! Files that an island sends and gets over HTTP (ADR 0030). The buttons send
//! the requests, and the page shows what came back.

use weave::http::{File, HttpError, Multipart, Request};
use weave::{Cancel, View, island, view, write};

use crate::mark_ready;

/// More than the buffers of a connection hold.
pub const LARGE: usize = 16 * 1024 * 1024;

/// The file that the user chose.
#[cfg(target_arch = "wasm32")]
fn chosen() -> Option<File> {
    use wasm_bindgen::JsCast;
    let document = web_sys::window()?.document()?;
    let input = document.get_element_by_id("choose")?;
    let input: web_sys::HtmlInputElement = input.dyn_into().ok()?;
    input.files()?.get(0).map(File::from)
}

#[cfg(not(target_arch = "wasm32"))]
fn chosen() -> Option<File> {
    None
}

/// `button` is the id of the button that was clicked.
async fn ask(button: &'static str, path: String, cancel: Cancel) -> Result<String, HttpError> {
    let photo = |bytes: Vec<u8>| File::new("tea.png", "image/PNG", bytes);
    let request = match button {
        "form" => Request::post(path)
            // The browser knows the boundary: this one is not sent.
            .header("Content-Type", "text/plain")
            .header("x-app", "yes")
            .multipart(
                Multipart::new()
                    .text("note", "茶\nだ")
                    .file("photo", photo((0..=255).collect()))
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
        "large" => Request::post(path)
            .multipart(Multipart::new().file("photo", photo(vec![7; LARGE]))),
        _ => Request::get(path),
    };
    let answer = request.send(&cancel).await?;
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

/// The requests go to `path`.
#[island]
pub fn Files(path: String) -> View {
    let send = write(move |button, cancel| ask(button, path.clone(), cancel));
    let buttons: Vec<View> = ["form", "chosen", "large", "download"]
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
