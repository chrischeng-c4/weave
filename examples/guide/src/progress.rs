//! The job of `/progress`: an event stream that `main.rs` adds with
//! `App::merge` (ADR 0019).

use std::convert::Infallible;
use std::time::Duration;

use axum::Router;
use axum::http::HeaderMap;
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::routing::get;
use futures_util::{Stream, stream};

/// The steps of the job.
const STEPS: u32 = 5;

/// One `message` for each step after `done`, then the event `done`.
fn job(done: u32) -> impl Stream<Item = Result<Event, Infallible>> {
    stream::unfold(done, |done| async move {
        let event = match done {
            step if step < STEPS => {
                tokio::time::sleep(Duration::from_millis(200)).await;
                let step = step + 1;
                Event::default().id(step.to_string()).data(step.to_string())
            }
            STEPS => Event::default().event("done").data("Done"),
            _ => return None,
        };
        Some((Ok(event), done + 1))
    })
}

/// The job has nothing to protect. A route with the data of a user must check
/// who asks.
async fn progress(headers: HeaderMap) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    // The browser sends this header when it connects again.
    let done = headers
        .get("last-event-id")
        .and_then(|id| id.to_str().ok()?.parse().ok())
        .unwrap_or(0)
        .min(STEPS);
    Sse::new(job(done)).keep_alive(KeepAlive::default())
}

pub fn routes() -> Router {
    Router::new().route("/api/progress", get(progress))
}
