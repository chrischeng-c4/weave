//! `GET /api/ticks`: an event stream with one event each second (ADR 0019).
//! `App::merge` adds it.

use std::convert::Infallible;
use std::time::Duration;

use axum::Router;
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::routing::get;
use futures_util::{Stream, stream};

fn ticks() -> impl Stream<Item = Result<Event, Infallible>> {
    stream::unfold(1_u64, |number| async move {
        let mut event = Event::default().data(number.to_string());
        if number == 1 {
            // A short wait of the browser before a new connection.
            event = event.retry(Duration::from_secs(1));
        } else {
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        Some((Ok(event), number + 1))
    })
}

pub fn routes() -> Router {
    Router::new().route(
        "/api/ticks",
        get(async || Sse::new(ticks()).keep_alive(KeepAlive::default())),
    )
}
