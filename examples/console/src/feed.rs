//! `GET /feed`: the events of the signed-in user, for the island in the shell.
//! `App::merge` adds it (ADR 0019).

use std::convert::Infallible;
use std::time::Duration;

use axum::Router;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::routing::get;
use futures_util::{Stream, stream};
use serde::Deserialize;
use weave::Sessions;

use crate::session::Login;

/// One event at once, and then one each second.
fn updates(user: String) -> impl Stream<Item = Result<Event, Infallible>> {
    stream::unfold((user, 1_u64), |(user, number)| async move {
        if number > 1 {
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        let event = Event::default().data(format!("{user}: update {number}"));
        Some((Ok(event), (user, number + 1)))
    })
}

/// Whose feed the island asks for.
#[derive(Deserialize)]
struct Wanted {
    #[serde(default)]
    user: String,
}

/// A merged route has no check of its own, so this one reads the session. It
/// does so when the stream connects: a sign-out in another tab does not end a
/// stream that runs. A stream connects again by itself, with the cookie of that
/// moment, so it also checks that the page was made for this user.
async fn feed(
    State(sessions): State<Sessions>,
    Query(wanted): Query<Wanted>,
    headers: HeaderMap,
) -> Result<Sse<impl Stream<Item = Result<Event, Infallible>>>, StatusCode> {
    let login: Login = sessions.read(&headers).ok_or(StatusCode::UNAUTHORIZED)?;
    if login.user != wanted.user {
        // The browser closes the stream and does not try again.
        return Err(StatusCode::FORBIDDEN);
    }
    Ok(Sse::new(updates(login.user)).keep_alive(KeepAlive::default()))
}

pub fn routes(sessions: Sessions) -> Router {
    Router::new().route("/feed", get(feed)).with_state(sessions)
}
