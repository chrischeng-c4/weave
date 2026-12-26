//! Event streams of `App::merge` and `App::api` over real TCP connections (ADR 0019).
//!
//! A channel says when the server sends an event, so no test depends on how
//! long a sleep takes.

use std::convert::Infallible;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::response::sse::{Event, Sse};
use axum::routing::get;
use tokio::sync::{mpsc, watch};
use weave::App;

use crate::streaming::{Answer, PATIENCE, start};

/// A route that sends what the test puts into the channel.
struct Feed {
    send: mpsc::UnboundedSender<Event>,
    dropped: watch::Receiver<bool>,
}

struct OnDrop(watch::Sender<bool>);

impl Drop for OnDrop {
    fn drop(&mut self) {
        self.0.send_replace(true);
    }
}

fn feed() -> (Router, Feed) {
    let (send, mut receive) = mpsc::unbounded_channel::<Event>();
    let (dropped, seen) = watch::channel(false);
    let stream = Arc::new(Mutex::new(None));
    let guard = OnDrop(dropped);
    *stream.lock().unwrap() = Some(futures_util::stream::poll_fn(move |context| {
        let _ = &guard;
        receive
            .poll_recv(context)
            .map(|event| event.map(Ok::<_, Infallible>))
    }));
    let router = Router::new().route(
        "/events",
        get(move || {
            let stream = stream.lock().unwrap().take().expect("one connection");
            async move { Sse::new(stream) }
        }),
    );
    let feed = Feed {
        send,
        dropped: seen,
    };
    (router, feed)
}

/// Each event arrives while the stream is still open.
async fn arrives_at_once(app: impl FnOnce(Router) -> App, path: &str, encoding: &str) {
    let (router, feed) = feed();
    let address = start(app(router)).await;
    let mut answer = Answer::get(address, path, encoding).await;
    while answer.head().is_none() {
        assert!(answer.read().await, "no headers");
    }
    let (head, _) = answer.head().expect("the headers");
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert_eq!(answer.header("content-type"), "text/event-stream");
    assert_eq!(answer.header("content-encoding"), "", "{head}");
    for word in ["first", "second", "third"] {
        let event = Event::default().data(word);
        feed.send.send(event).expect("the stream is open");
        answer.until(&format!("data: {word}\n\n")).await;
    }
}

#[tokio::test]
async fn each_event_arrives_at_once_with_the_default_compression() {
    for encoding in ["", "gzip", "br"] {
        arrives_at_once(|router| App::new().merge(router), "/events", encoding).await;
    }
}

#[tokio::test]
async fn an_event_stream_of_api_arrives_at_once_with_and_without_a_base_path() {
    let api = |router| App::new().api(Router::new().nest("/api", router));
    arrives_at_once(api, "/api/events", "br").await;
    let nested = |router| api(router).base_path_nested("/app");
    arrives_at_once(nested, "/app/api/events", "gzip").await;
}

/// A proxy strips the prefix of `base_path`, so the route stays at `/`.
#[tokio::test]
async fn an_event_stream_works_with_a_base_path() {
    let app = |router| App::new().base_path("/app").merge(router);
    arrives_at_once(app, "/events", "gzip").await;
}

#[tokio::test]
async fn an_event_stream_works_with_a_nested_base_path() {
    let app = |router| App::new().base_path_nested("/app").merge(router);
    arrives_at_once(app, "/app/events", "br").await;
}

#[tokio::test]
async fn the_time_limit_of_pages_does_not_end_a_stream() {
    outlives_the_time_limit(|app, router| app.merge(router), "/events").await;
}

/// The limit holds for the handler of the route, not for its stream.
#[tokio::test]
async fn the_time_limit_does_not_end_a_stream_of_api() {
    let add = |app: App, router| app.api(Router::new().nest("/api", router));
    outlives_the_time_limit(add, "/api/events").await;
}

async fn outlives_the_time_limit(add: impl FnOnce(App, Router) -> App, path: &str) {
    let (router, feed) = feed();
    let app = App::new()
        .timeout(Some(Duration::from_millis(20)))
        .route("/hang", |_| std::future::pending::<weave::View>());
    let address = start(add(app, router)).await;
    let mut answer = Answer::get(address, path, "").await;
    feed.send
        .send(Event::default().data("before"))
        .expect("open");
    answer.until("data: before").await;
    // A page that hangs gets its 500 when the limit has passed. The stream is
    // older than that page, so its own age is over the limit too.
    let mut hang = Answer::get(address, "/hang", "").await;
    while hang.head().is_none() {
        assert!(hang.read().await, "no headers");
    }
    let (head, _) = hang.head().expect("the headers");
    assert!(head.starts_with("HTTP/1.1 500"), "{head}");
    feed.send
        .send(Event::default().data("after"))
        .expect("open");
    answer.until("data: after").await;
}

#[tokio::test]
async fn a_client_that_goes_away_drops_the_stream() {
    let (router, mut feed) = feed();
    let address = start(App::new().merge(router)).await;
    let mut answer = Answer::get(address, "/events", "").await;
    feed.send.send(Event::default().data("open")).expect("open");
    answer.until("data: open").await;
    drop(answer);
    tokio::time::timeout(PATIENCE, feed.dropped.wait_for(|dropped| *dropped))
        .await
        .expect("the stream is dropped")
        .expect("the channel lives");
}
