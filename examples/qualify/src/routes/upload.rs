//! `/upload`: an enhanced form with a file, sent as `multipart/form-data` (M5).
//! The content is not kept.

use weave::{PageRequest, PageResult, View, view};

use crate::islands::loaded_at::{LoadedAt, LoadedAtProps};

fn form(received: Option<String>, error: bool) -> View {
    let done = received.map(|text| view! { <p id="received" role="status">{text}</p> });
    let problem = error.then(|| view! { <p id="photo-error">"Choose a file."</p> });
    let invalid = if error { "true" } else { "false" };
    let described = if error { "photo-error" } else { "" };
    view! {
        <LoadedAt/>
        <main>
            <h1>"Upload"</h1>
            <p>"The server reads the file and keeps only its name and size. At most 20 MiB."</p>
            {done}
            <form method="post" enctype="multipart/form-data">
                <label>
                    "Photo"
                    <input
                        id="photo"
                        name="photo"
                        type="file"
                        accept="image/*"
                        aria-invalid=invalid
                        aria-describedby=described
                    />
                </label>
                {problem}
                <button id="send" type="submit">"Send"</button>
            </form>
        </main>
    }
}

pub async fn page(_request: PageRequest) -> View {
    form(None, false)
}

pub async fn action(request: PageRequest) -> PageResult {
    // A browser sends an empty part with an empty name when no file is chosen.
    let file = request
        .file("photo")
        .filter(|file| !file.file_name().is_empty());
    match file {
        Some(file) => {
            let text = format!(
                "Received: {}, {} bytes",
                file.file_name(),
                file.bytes().len()
            );
            form(Some(text), false).into()
        }
        None => PageResult::from(form(None, true)).status(422),
    }
}
