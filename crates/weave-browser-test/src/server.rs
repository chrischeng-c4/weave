//! The server under test.

mod policy;
mod watch;

use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use tokio::net::TcpListener;
use tokio::task::JoinHandle;
use tokio::time::Instant;

pub use watch::{PolicyReport, Received};

use watch::{Rule, Watch};

/// A router on a free local port. It stops when the value is dropped.
///
/// A server of [`TestServer::start`] only serves. A server of
/// [`TestServer::watch`] also tells a test what a driver of a browser cannot
/// see: the requests and the reports of the content security policy. It holds,
/// refuses and cuts requests. Its methods panic on a server of
/// [`TestServer::start`].
///
/// ```no_run
/// # async fn example(app: axum::Router) {
/// use weave_browser_test::{Page, TestServer};
///
/// let server = TestServer::watch(app).await;
/// let page = Page::open_basic().await;
/// server.hold("/api/tasks");
/// page.goto(&server.url("/")).await;
/// page.click("#save").await;
/// server.wait_for_received("/api/tasks", 1).await;
/// page.expect("a busy button", "save.disabled").await;
/// server.release();
/// page.wait_for("the answer", "!save.disabled").await;
/// # }
/// ```
pub struct TestServer {
    origin: String,
    task: JoinHandle<()>,
    /// What [`TestServer::watch`] keeps, with its port.
    watch: Option<(Arc<Watch>, u16)>,
    /// How long a wait can take.
    pub timeout: Duration,
}

/// How often a wait looks again.
const AGAIN: Duration = Duration::from_millis(10);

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
        Self::new(format!("http://{address}"), task, None)
    }

    /// Serves `router` as [`TestServer::start`] does, and watches it.
    ///
    /// Three things differ from [`TestServer::start`]:
    ///
    /// - The server closes each connection after one answer, so a connection
    ///   has one request.
    /// - Each policy header gets one more `report-uri`, for
    ///   [`TestServer::reports`]. A `report-to` directive is removed, because a
    ///   browser that has it ignores `report-uri`. No rule changes. A policy
    ///   in a `<meta>` element gives no report.
    /// - It listens on `::1` too, when the machine has it, for
    ///   [`TestServer::localhost_url`].
    ///
    /// # Panics
    ///
    /// When no local port can be bound.
    pub async fn watch(router: Router) -> Self {
        let (watch, port, task) = watch::serve(router).await;
        Self::new(
            format!("http://127.0.0.1:{port}"),
            task,
            Some((watch, port)),
        )
    }

    fn new(origin: String, task: JoinHandle<()>, watch: Option<(Arc<Watch>, u16)>) -> Self {
        Self {
            origin,
            task,
            watch,
            timeout: Duration::from_secs(10),
        }
    }

    /// The URL of a path such as `/`, with `127.0.0.1`.
    pub fn url(&self, path: &str) -> String {
        format!("{}{path}", self.origin)
    }

    fn watched(&self, method: &str) -> &(Arc<Watch>, u16) {
        self.watch
            .as_ref()
            .unwrap_or_else(|| panic!("`{method}` needs a server from `TestServer::watch`"))
    }

    /// The URL of a path with `localhost`. For a browser it is another site
    /// than [`TestServer::url`]: cookies and storage of one are not there for
    /// the other.
    ///
    /// # Panics
    ///
    /// On a server of [`TestServer::start`].
    pub fn localhost_url(&self, path: &str) -> String {
        let (_, port) = self.watched("localhost_url");
        format!("http://localhost:{port}{path}")
    }

    /// Every request that the server got, in the order of their arrival, also
    /// those that it held, refused or cut. The reports of the policy are not
    /// in it.
    ///
    /// # Panics
    ///
    /// On a server of [`TestServer::start`].
    pub fn received(&self) -> Vec<Received> {
        self.watched("received").0.state().received.clone()
    }

    /// Waits until the server got at least `count` requests to a path such as
    /// `/api/tasks`, with any method and query.
    ///
    /// # Panics
    ///
    /// When they do not come within [`TestServer::timeout`], and on a server of
    /// [`TestServer::start`].
    pub async fn wait_for_received(&self, path: &str, count: usize) {
        let (watch, _) = self.watched("wait_for_received");
        check_path(path);
        self.wait_until(watch, &format!("{count} requests to {path}"), || {
            let state = watch.state();
            let sent = state.received.iter().filter(|sent| sent.is_for(path));
            sent.count() >= count
        })
        .await;
    }

    /// Holds the requests to a path from now on, with each method and any
    /// query. The path is the one that the browser sends, percent-encoded, for
    /// example `/a%20b`, without a query. So it is for [`TestServer::refuse`],
    /// [`TestServer::cut`] and [`TestServer::wait_for_received`]. It holds them
    /// until [`TestServer::release`]. A rule of `hold` or
    /// [`TestServer::refuse`] replaces the one before for the path.
    ///
    /// # Panics
    ///
    /// On a server of [`TestServer::start`].
    pub fn hold(&self, path: &str) {
        let (watch, _) = self.watched("hold");
        check_path(path);
        watch.rule(path, Rule::Hold);
    }

    /// Refuses the requests to a path from now on: the server closes the
    /// connection without an answer, and the browser sees a network error.
    /// Requests that are held stay held.
    ///
    /// A browser can send a request again, without a word, when its connection
    /// closes without an answer. Chromium does so on a connection that it used
    /// before, and also on one that it had only opened in advance. So a refused
    /// request can be in [`TestServer::received`] more than one time: assert
    /// that it came, not how often. The page sees a network error.
    ///
    /// # Panics
    ///
    /// On a server of [`TestServer::start`].
    pub fn refuse(&self, path: &str) {
        let (watch, _) = self.watched("refuse");
        check_path(path);
        watch.rule(path, Rule::Refuse);
    }

    /// Gives the held requests to the router, and removes all rules of
    /// [`TestServer::hold`] and [`TestServer::refuse`].
    ///
    /// # Panics
    ///
    /// On a server of [`TestServer::start`].
    pub fn release(&self) {
        self.watched("release").0.release();
    }

    /// Closes the connection of each request to a path that is open: its answer
    /// is not complete yet, for example a stream, or it is held. The browser
    /// sees a network error. The result is their number.
    ///
    /// A request that has no answer yet can be sent again by the browser, as
    /// for [`TestServer::refuse`].
    ///
    /// An answer whose last byte left a moment ago can still count. A
    /// connection that was upgraded, for example a WebSocket, is not cut.
    ///
    /// # Panics
    ///
    /// When no request to the path is open, and on a server of
    /// [`TestServer::start`].
    pub fn cut(&self, path: &str) -> usize {
        let (watch, _) = self.watched("cut");
        check_path(path);
        let cut = watch.cut(path);
        assert!(
            cut > 0,
            "no request to {path} is open, so nothing can be cut"
        );
        cut
    }

    /// The reports of the content security policy, in the order of their
    /// arrival. A browser sends one a moment after the violation, so wait with
    /// [`TestServer::wait_for_report`].
    ///
    /// **An empty list does not show that there was no violation:** its report
    /// can still be on the way, and nothing says when the last one is there.
    /// To check that a policy blocks nothing that the page needs, check what
    /// the page does, for example a computed style. A page of [`crate::Page::open`]
    /// has all violations in `Page::violations`.
    ///
    /// # Panics
    ///
    /// On a server of [`TestServer::start`].
    pub fn reports(&self) -> Vec<PolicyReport> {
        self.watched("reports").0.state().reports.clone()
    }

    /// Waits until there is at least one report.
    ///
    /// # Panics
    ///
    /// When none comes within [`TestServer::timeout`], and on a server of
    /// [`TestServer::start`].
    pub async fn wait_for_report(&self) {
        let (watch, _) = self.watched("wait_for_report");
        self.wait_until(watch, "a report of the policy", || {
            !watch.state().reports.is_empty()
        })
        .await;
    }

    async fn wait_until(&self, watch: &Watch, what: &str, holds: impl Fn() -> bool) {
        let end = Instant::now() + self.timeout;
        while !holds() {
            assert!(
                Instant::now() <= end,
                "waited for {what}\n{}",
                watch.describe()
            );
            tokio::time::sleep(AGAIN).await;
        }
    }
}

/// A path with a query would match no request, and say nothing.
fn check_path(path: &str) {
    assert!(
        !path.contains(['?', '#']),
        "`{path}` is not a path: give it without a query and a fragment"
    );
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}
