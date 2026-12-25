//! The event stream of the tests. The test says what each connection gets.

use std::convert::Infallible;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::extract::RawQuery;
use axum::http::{HeaderMap, header};
use axum::routing::get;
use tokio::sync::{mpsc, watch};

const PATIENCE: Duration = Duration::from_secs(10);

/// One request for the stream.
pub struct Connection {
    send: Mutex<Option<mpsc::UnboundedSender<String>>>,
    /// The query of the request, or `""`.
    pub query: String,
    /// The header `Last-Event-ID` of the request.
    pub last_event_id: Option<String>,
    closed: watch::Receiver<bool>,
}

impl Connection {
    /// Sends the text in one piece.
    pub fn send(&self, text: &str) {
        let send = self.send.lock().unwrap();
        let send = send.as_ref().expect("the stream did not end");
        send.send(text.to_owned()).expect("the client is there");
    }

    /// Ends the response. The browser then connects again.
    pub fn end(&self) {
        self.send.lock().unwrap().take();
    }

    pub fn is_closed(&self) -> bool {
        *self.closed.borrow()
    }

    /// Waits until the server dropped the stream.
    pub async fn closed(&self) {
        let mut closed = self.closed.clone();
        tokio::time::timeout(PATIENCE, closed.wait_for(|closed| *closed))
            .await
            .expect("the server sees the connection end")
            .expect("the stream reports its end");
    }
}

struct OnDrop(watch::Sender<bool>);

impl Drop for OnDrop {
    fn drop(&mut self) {
        self.0.send_replace(true);
    }
}

#[derive(Clone)]
pub struct Hub(Arc<watch::Sender<Vec<Arc<Connection>>>>);

impl Hub {
    pub fn new() -> Self {
        Self(Arc::new(watch::Sender::new(Vec::new())))
    }

    pub fn router(&self, path: &str) -> Router {
        let hub = self.clone();
        Router::new().route(
            path,
            get(move |RawQuery(query): RawQuery, headers: HeaderMap| {
                let body = hub.accept(query.unwrap_or_default(), &headers);
                async move { ([(header::CONTENT_TYPE, "text/event-stream")], body) }
            }),
        )
    }

    fn accept(&self, query: String, headers: &HeaderMap) -> Body {
        let (send, mut receive) = mpsc::unbounded_channel::<String>();
        let (dropped, closed) = watch::channel(false);
        // A comment, as a server that keeps a stream alive sends. Firefox
        // reports the stream as open only with the first byte of the body,
        // Chromium already with the headers.
        send.send(":\n\n".to_owned()).expect("the receiver is here");
        let connection = Arc::new(Connection {
            send: Mutex::new(Some(send)),
            query,
            last_event_id: headers
                .get("last-event-id")
                .map(|id| id.to_str().expect("text").to_owned()),
            closed,
        });
        self.0.send_modify(|all| all.push(connection));
        let guard = OnDrop(dropped);
        Body::from_stream(futures_util::stream::poll_fn(move |context| {
            let _ = &guard;
            receive
                .poll_recv(context)
                .map(|text| text.map(Ok::<_, Infallible>))
        }))
    }

    pub fn count(&self) -> usize {
        self.0.borrow().len()
    }

    /// The connections that the server still holds.
    pub fn live(&self) -> usize {
        self.0
            .borrow()
            .iter()
            .filter(|one| !one.is_closed())
            .count()
    }

    /// The connection with this query, when the request is here.
    pub async fn with_query(&self, query: &str) -> Arc<Connection> {
        let mut all = self.0.subscribe();
        let all = tokio::time::timeout(
            PATIENCE,
            all.wait_for(|all| all.iter().any(|one| one.query == query)),
        )
        .await
        .unwrap_or_else(|_| panic!("no connection with the query {query}"))
        .expect("the hub lives");
        let found = all.iter().find(|one| one.query == query);
        Arc::clone(found.expect("it is there"))
    }

    /// The connection number `index`, from 0, when the request is here.
    pub async fn nth(&self, index: usize) -> Arc<Connection> {
        let mut all = self.0.subscribe();
        let all = tokio::time::timeout(PATIENCE, all.wait_for(|all| all.len() > index))
            .await
            .unwrap_or_else(|_| panic!("no connection number {index}"))
            .expect("the hub lives");
        Arc::clone(&all[index])
    }
}
