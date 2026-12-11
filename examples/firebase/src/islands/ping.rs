//! A button that calls `/api/ping` with the App Check token.

use weave::{View, island, signal, view};
use weave_firebase::{get_with_app_check, spawn_local};

#[island]
pub fn Ping(start: String) -> View {
    let (result, set_result) = signal(start);
    view! {
        <button
            id="ping"
            on:click=move |_| {
                set_result.set("Sending.".to_owned());
                spawn_local(async move {
                    let text = match get_with_app_check("/api/ping").await {
                        Ok(reply) => format!("{}: {}", reply.status, reply.body),
                        Err(error) => format!("No request: {error}"),
                    };
                    set_result.set(text);
                });
            }
        >
            "Ping"
        </button>
        <p id="result">{result}</p>
    }
}
