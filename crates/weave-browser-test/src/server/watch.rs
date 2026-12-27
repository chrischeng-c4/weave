//! The server of `TestServer::watch`: an HTTP/1.1 server that keeps what came,
//! and that can hold, refuse and cut.

use std::collections::HashMap;
use std::convert::Infallible;
use std::net::Ipv4Addr;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode, header};
use axum::response::Response;
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use serde_json::Value;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Notify, oneshot};
use tokio::task::{JoinHandle, JoinSet};
use tower::ServiceExt as _;

use super::policy::with_report_uri;

/// Where a browser sends the reports of a policy that blocks, and of one that
/// only reports. Not all browsers say in a report which one it was.
const REPORTS: &str = "/.weave-browser-test/report";
const REPORTS_ONLY: &str = "/.weave-browser-test/report-only";

/// The text of a longer report is lost. It still counts, without a directive.
const REPORT_LIMIT: usize = 1024 * 1024;

/// A request that a server of [`crate::TestServer::watch`] received.
#[derive(Clone, Debug)]
pub struct Received {
    /// `GET`, `POST` and so on.
    pub method: String,
    /// The path with its query, for example `/list?page=2`.
    pub path: String,
    headers: HeaderMap,
}

impl Received {
    /// The value of a header, or `None` when there is none. The case of the
    /// name does not matter. Of a header that is there more than once it is
    /// the first value.
    ///
    /// # Panics
    ///
    /// When there is such a header and its value is not ASCII text.
    pub fn header(&self, name: &str) -> Option<&str> {
        let value = self.headers.get(name)?;
        Some(
            value
                .to_str()
                .unwrap_or_else(|_| panic!("the header `{name}` is no ASCII text")),
        )
    }

    /// Whether it asks for this path, with any query.
    pub(super) fn is_for(&self, path: &str) -> bool {
        self.path.split('?').next() == Some(path)
    }
}

/// A report of the content security policy, from a server of
/// [`crate::TestServer::watch`].
#[derive(Clone, Debug)]
pub struct PolicyReport {
    /// The directive, for example `img-src`. Empty when the report cannot be
    /// read.
    pub directive: String,
    /// What was blocked: a URL, or a word such as `inline`.
    pub blocked: String,
    /// The URL of the page.
    pub document: String,
    /// Whether the policy only reports, and blocks nothing.
    pub report_only: bool,
    /// The whole report as the browser sent it, or its text when it is no
    /// JSON.
    pub body: Value,
}

impl PolicyReport {
    fn read(bytes: &[u8], report_only: bool) -> Self {
        let body: Value = serde_json::from_slice(bytes)
            .unwrap_or_else(|_| String::from_utf8_lossy(bytes).into_owned().into());
        let of = |name: &str| body["csp-report"][name].as_str().unwrap_or_default();
        let directive = match of("effective-directive") {
            "" => of("violated-directive"),
            directive => directive,
        };
        Self {
            directive: directive
                .split_ascii_whitespace()
                .next()
                .unwrap_or_default()
                .to_owned(),
            blocked: of("blocked-uri").to_owned(),
            document: of("document-uri").to_owned(),
            report_only: report_only || of("disposition") == "report",
            body,
        }
    }
}

/// What happens to the requests to a path.
#[derive(Clone, Copy)]
pub(super) enum Rule {
    Hold,
    Refuse,
}

/// What happens to one request.
enum Next {
    Send,
    Hold(oneshot::Receiver<()>),
    Refuse,
}

#[derive(Default)]
pub(super) struct State {
    pub(super) received: Vec<Received>,
    pub(super) reports: Vec<PolicyReport>,
    rules: HashMap<String, Rule>,
    /// The held requests. Each one goes on when its sender is used.
    held: Vec<oneshot::Sender<()>>,
    /// The connections with a request that is not answered in full, with the
    /// path of the request.
    open: HashMap<u64, (String, Arc<Notify>)>,
}

/// What the server and the test share.
#[derive(Default)]
pub(super) struct Watch {
    state: Mutex<State>,
}

impl Watch {
    pub(super) fn state(&self) -> MutexGuard<'_, State> {
        // A panic of a test with the lock must not hide its message behind
        // one of the lock.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn rule(&self, path: &str, rule: Rule) {
        self.state().rules.insert(path.to_owned(), rule);
    }

    pub(super) fn release(&self) {
        let mut state = self.state();
        state.rules.clear();
        for held in state.held.drain(..) {
            // The request can be gone, for example when the page was left.
            let _ = held.send(());
        }
    }

    /// Keeps a request, and says what happens to it.
    fn arrived(&self, id: u64, request: &axum::http::Request<Body>, end: &Arc<Notify>) -> Next {
        let path = request.uri().path();
        let mut state = self.state();
        state.received.push(Received {
            method: request.method().to_string(),
            path: request
                .uri()
                .path_and_query()
                .map_or_else(|| path.to_owned(), ToString::to_string),
            headers: request.headers().clone(),
        });
        state.open.insert(id, (path.to_owned(), Arc::clone(end)));
        match state.rules.get(path) {
            None => Next::Send,
            Some(Rule::Hold) => {
                let (release, held) = oneshot::channel();
                state.held.push(release);
                Next::Hold(held)
            }
            Some(Rule::Refuse) => Next::Refuse,
        }
    }

    /// Ends the connections of the open requests to a path.
    pub(super) fn cut(&self, path: &str) -> usize {
        let mut state = self.state();
        let before = state.open.len();
        state.open.retain(|_, (of, end)| {
            let cut = of == path;
            if cut {
                end.notify_one();
            }
            !cut
        });
        before - state.open.len()
    }

    /// What came, for a failure.
    pub(super) fn describe(&self) -> String {
        let state = self.state();
        let received: Vec<String> = state
            .received
            .iter()
            .map(|sent| format!("{} {}", sent.method, sent.path))
            .collect();
        let reports: Vec<String> = state
            .reports
            .iter()
            .map(|report| format!("{} {}", report.directive, report.blocked))
            .collect();
        format!("received: {received:?}\nreports: {reports:?}")
    }
}

/// Listens on `127.0.0.1`, and with the same port on `::1` when the machine
/// has it: a browser can try that one first for `localhost`, and it must not
/// reach the program of somebody else.
async fn listen() -> (TcpListener, Option<TcpListener>, u16) {
    for _ in 0..20 {
        let four = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .expect("a free local port");
        let port = four
            .local_addr()
            .expect("the address of the listener")
            .port();
        match TcpListener::bind(("::1", port)).await {
            Ok(six) => return (four, Some(six), port),
            // The machine has no `::1`.
            Err(_) if TcpListener::bind(("::1", 0)).await.is_err() => return (four, None, port),
            Err(_) => {}
        }
    }
    panic!("no port that is free on 127.0.0.1 and on ::1");
}

async fn accept(listener: Option<&TcpListener>) -> TcpStream {
    let Some(listener) = listener else {
        return std::future::pending().await;
    };
    loop {
        // An error is about one connection that did not come to be.
        match listener.accept().await {
            Ok((stream, _)) => return stream,
            Err(_) => tokio::time::sleep(super::AGAIN).await,
        }
    }
}

/// Starts the server. Its task owns the connections, so they end with it.
pub(super) async fn serve(router: Router) -> (Arc<Watch>, u16, JoinHandle<()>) {
    let (four, six, port) = listen().await;
    let watch = Arc::new(Watch::default());
    let shared = Arc::clone(&watch);
    let task = tokio::spawn(async move {
        let mut connections = JoinSet::new();
        for id in 0.. {
            let stream = tokio::select! {
                stream = accept(Some(&four)) => stream,
                stream = accept(six.as_ref()) => stream,
            };
            connections.spawn(connection(stream, id, router.clone(), Arc::clone(&shared)));
            while connections.try_join_next().is_some() {}
        }
    });
    (watch, port, task)
}

/// One connection, which has one request.
async fn connection(stream: TcpStream, id: u64, router: Router, watch: Arc<Watch>) {
    let end = Arc::new(Notify::new());
    // Also when a handler panics.
    let _open = Open(Arc::clone(&watch), id);
    let service = {
        let watch = Arc::clone(&watch);
        let end = Arc::clone(&end);
        service_fn(move |request: axum::http::Request<Incoming>| {
            answer(
                request.map(Body::new),
                id,
                router.clone(),
                Arc::clone(&watch),
                Arc::clone(&end),
            )
        })
    };
    let served = hyper::server::conn::http1::Builder::new()
        .keep_alive(false)
        .serve_connection(TokioIo::new(stream), service)
        .with_upgrades();
    // Dropping the connection closes it, in the middle of an answer too.
    tokio::select! {
        // A browser that goes away is no failure of the server.
        _ = served => {}
        () = end.notified() => {}
    }
}

/// Takes the request of a connection from the open ones when it is over.
struct Open(Arc<Watch>, u64);

impl Drop for Open {
    fn drop(&mut self) {
        self.0.state().open.remove(&self.1);
    }
}

async fn answer(
    request: axum::http::Request<Body>,
    id: u64,
    router: Router,
    watch: Arc<Watch>,
    end: Arc<Notify>,
) -> Result<Response, Infallible> {
    let path = request.uri().path();
    if path == REPORTS || path == REPORTS_ONLY {
        let report_only = path == REPORTS_ONLY;
        let body = axum::body::to_bytes(request.into_body(), REPORT_LIMIT)
            .await
            .unwrap_or_default();
        let report = PolicyReport::read(&body, report_only);
        watch.state().reports.push(report);
        let mut response = Response::new(Body::empty());
        *response.status_mut() = StatusCode::NO_CONTENT;
        return Ok(response);
    }
    // The lock is gone before the first wait.
    let next = watch.arrived(id, &request, &end);
    match next {
        Next::Send => {}
        Next::Hold(held) => {
            // The server is gone when no release can come.
            if held.await.is_err() {
                return std::future::pending().await;
            }
        }
        Next::Refuse => {
            end.notify_one();
            return std::future::pending().await;
        }
    }
    let mut response = router.oneshot(request).await?;
    add_reports(
        response.headers_mut(),
        &header::CONTENT_SECURITY_POLICY,
        REPORTS,
    );
    add_reports(
        response.headers_mut(),
        &header::CONTENT_SECURITY_POLICY_REPORT_ONLY,
        REPORTS_ONLY,
    );
    Ok(response)
}

/// Gives each policy header of this name the address for the reports.
fn add_reports(headers: &mut HeaderMap, name: &HeaderName, address: &str) {
    let values: Vec<HeaderValue> = headers.get_all(name).iter().cloned().collect();
    if values.is_empty() {
        return;
    }
    headers.remove(name);
    for value in values {
        let changed = with_report_uri(value.as_bytes(), address);
        let changed = HeaderValue::from_bytes(&changed).expect("the bytes of a header");
        headers.append(name, changed);
    }
}
