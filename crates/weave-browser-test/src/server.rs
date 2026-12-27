//! The server under test.

mod policy;

use std::time::Duration;

use axum::Router;
use serde_json::Value;
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

/// A request that a server of [`TestServer::watch`] received.
#[derive(Clone, Debug)]
pub struct Received {
    /// `GET`, `POST` and so on.
    pub method: String,
    /// The path with its query, for example `/list?page=2`.
    pub path: String,
}

impl Received {
    /// The value of a header. The case of the name does not matter.
    pub fn header(&self, name: &str) -> Option<&str> {
        todo!("{name}")
    }
}

/// A report of the content security policy, from a server of
/// [`TestServer::watch`].
#[derive(Clone, Debug)]
pub struct PolicyReport {
    /// The directive, for example `img-src`.
    pub directive: String,
    /// What was blocked: a URL, or a word such as `inline`.
    pub blocked: String,
    /// The URL of the page.
    pub document: String,
    /// Whether the policy only reports, and blocks nothing.
    pub report_only: bool,
    /// The whole report as the browser sent it.
    pub body: Value,
}

/// A router on a free local port. It stops when the value is dropped.
pub struct TestServer {
    origin: String,
    task: JoinHandle<()>,
    /// How long a wait can take.
    pub timeout: Duration,
}

impl TestServer {
    /// Serves `router`, for example `app.into_router()`.
    ///
    /// # Panics
    ///
    /// When no local port can be bound.
    pub async fn start(router: Router) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("a free local port");
        let address = listener.local_addr().expect("the address of the listener");
        let task = tokio::spawn(async move {
            axum::serve(listener, router)
                .await
                .expect("the server under test runs");
        });
        Self {
            origin: format!("http://{address}"),
            task,
            timeout: Duration::from_secs(10),
        }
    }

    pub async fn watch(router: Router) -> Self {
        todo!("{router:?}")
    }

    /// The URL of a path such as `/`.
    pub fn url(&self, path: &str) -> String {
        format!("{}{path}", self.origin)
    }

    pub fn localhost_url(&self, path: &str) -> String {
        todo!("{path}")
    }

    pub fn received(&self) -> Vec<Received> {
        todo!()
    }

    pub async fn wait_for_received(&self, path: &str, count: usize) {
        todo!("{path} {count}")
    }

    pub fn hold(&self, path: &str) {
        todo!("{path}")
    }

    pub fn refuse(&self, path: &str) {
        todo!("{path}")
    }

    pub fn release(&self) {
        todo!()
    }

    pub fn cut(&self, path: &str) -> usize {
        todo!("{path}")
    }

    pub fn reports(&self) -> Vec<PolicyReport> {
        todo!()
    }

    pub async fn wait_for_report(&self) {
        todo!()
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}
