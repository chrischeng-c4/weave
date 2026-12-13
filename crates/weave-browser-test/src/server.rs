//! The server under test.

use axum::Router;
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

/// A router on a free local port. It stops when the value is dropped.
pub struct TestServer {
    origin: String,
    task: JoinHandle<()>,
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
        }
    }

    /// The URL of a path such as `/`.
    pub fn url(&self, path: &str) -> String {
        format!("{}{path}", self.origin)
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}
