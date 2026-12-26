//! A post goes on in Firefox when a page load keeps the page (ADR 0011,
//! decision 18), in a real browser. Run it with:
//! `cargo test -p todos --test keepalive -- --include-ignored`
//!
//! Each test holds the action until the page did what the test is about.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use axum::extract::Request;
use axum::http::{Method, StatusCode};
use axum::middleware::Next;
use axum::routing::{get, post};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Semaphore;
use tokio::task::{JoinHandle, JoinSet};
use weave::{App, PageRequest, PageResult, View, view};
use weave_browser_test::{Page, TestServer};

type Layout = fn(View) -> View;

/// The bytes of all `keepalive` bodies that can be on their way.
const QUOTA: usize = 65536;

/// What a field of the urlencoded form adds to its text: `text=`.
const NAME: usize = 5;

fn firefox() -> bool {
    std::env::var("WEAVE_BROWSER").is_ok_and(|browser| browser == "firefox")
}

macro_rules! layout {
    ($name:ident, $($mark:tt)*) => {
        fn $name(page: View) -> View {
            view! {
                <html lang="en">
                    <head><meta charset="utf-8"/><title>"Posts"</title></head>
                    <body><main $($mark)*>{page}</main></body>
                </html>
            }
        }
    };
}

layout!(plain,);
layout!(shell, data - weave - shell = "site");

const LAYOUTS: [(&str, Layout); 2] = [("plain", plain), ("shell", shell)];

/// What the server saw.
#[derive(Clone)]
struct Seen {
    /// The size of the text or of the file, one for each run of the action.
    runs: Arc<Mutex<Vec<usize>>>,
    /// The actions that gave their answer.
    done: Arc<AtomicUsize>,
    /// The actions that the server dropped before their answer, because the
    /// connection was gone.
    dropped: Arc<AtomicUsize>,
    /// The page loads that got 204.
    empty: Arc<AtomicUsize>,
    /// Each permit lets one action answer.
    gate: Arc<Semaphore>,
    /// From now on a page load of `/save` waits for a permit of `pages`.
    slow: Arc<AtomicBool>,
    pages: Arc<Semaphore>,
}

impl Default for Seen {
    fn default() -> Self {
        Self {
            runs: Arc::default(),
            done: Arc::default(),
            dropped: Arc::default(),
            empty: Arc::default(),
            gate: Arc::new(Semaphore::new(0)),
            slow: Arc::default(),
            pages: Arc::new(Semaphore::new(0)),
        }
    }
}

impl Seen {
    fn ran(&self, size: usize) {
        let mut runs = self.runs.lock().unwrap_or_else(PoisonError::into_inner);
        runs.push(size);
    }

    fn runs(&self) -> Vec<usize> {
        let runs = self.runs.lock().unwrap_or_else(PoisonError::into_inner);
        runs.clone()
    }
}

/// Counts an action that ends without an answer.
struct Held(Option<Arc<AtomicUsize>>);

impl Drop for Held {
    fn drop(&mut self) {
        if let Some(dropped) = &self.0 {
            dropped.fetch_add(1, Ordering::SeqCst);
        }
    }
}

fn forms() -> View {
    view! {
        <h1>"Home"</h1>
        <form id="form" method="post" action="/save">
            <textarea id="text" name="text">"ada"</textarea>
            <button id="send" type="submit">"Send"</button>
        </form>
        <form id="upload" method="post" action="/save" enctype="multipart/form-data">
            <input id="file" type="file" name="file"/>
            <button id="attach" type="submit">"Attach"</button>
        </form>
        <a id="nothing" href="/nothing">"Nothing"</a>
    }
}

fn app(layout: Layout, seen: &Seen) -> axum::Router {
    let action = seen.clone();
    let empty = seen.empty.clone();
    let loads = seen.clone();
    App::new()
        .layout(layout)
        .route("/", |_: PageRequest| async { forms() })
        .route("/other", |_: PageRequest| async {
            view! { <h1>"Other"</h1> }
        })
        .route("/save", |_: PageRequest| async { forms() })
        .action("/save", move |request: PageRequest| {
            let seen = action.clone();
            let file = request.files("file").first().map(|file| file.bytes().len());
            let size = file.unwrap_or_else(|| request.form("text").unwrap_or("").len());
            async move {
                seen.ran(size);
                let mut held = Held(Some(seen.dropped.clone()));
                seen.gate.acquire().await.expect("the gate").forget();
                held.0 = None;
                seen.done.fetch_add(1, Ordering::SeqCst);
                PageResult::from(view! { <h1>"Saved"</h1> })
            }
        })
        .into_router()
        .route(
            "/nothing",
            get(move || {
                empty.fetch_add(1, Ordering::SeqCst);
                async { StatusCode::NO_CONTENT }
            }),
        )
        // A request of the app's own, which stays on its way.
        .route("/hold", post(std::future::pending::<()>))
        .route("/favicon.ico", get(|| async { StatusCode::NO_CONTENT }))
        .route(
            "/worker.js",
            get(|| async { ([("content-type", "text/javascript")], WORKER) }),
        )
        .layer(axum::middleware::from_fn(
            move |request: Request, next: Next| {
                let seen = loads.clone();
                async move {
                    if request.method() == Method::GET && seen.slow.load(Ordering::SeqCst) {
                        seen.pages.acquire().await.expect("the gate").forget();
                    }
                    next.run(request).await
                }
            },
        ))
}

/// A service worker that answers each post itself.
const WORKER: &str = "addEventListener('activate', e => e.waitUntil(clients.claim())); \
    addEventListener('fetch', e => { if (e.request.method === 'POST') \
        e.respondWith(new Response('<main><h1>From the worker</h1></main>', \
            {headers: {'content-type': 'text/html'}})) });";

async fn until(what: &str, holds: impl Fn() -> bool) {
    for _ in 0..200 {
        if holds() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("waited for {what}");
}

async fn pause() {
    tokio::time::sleep(Duration::from_millis(500)).await;
}

struct Run {
    server: TestServer,
    page: Page,
    seen: Seen,
}

impl Run {
    /// The page of the forms. `before` runs before its scripts.
    async fn open(layout: Layout, before: &str) -> Self {
        let seen = Seen::default();
        let server = TestServer::start(app(layout, &seen)).await;
        let page = Page::open().await;
        if !before.is_empty() {
            page.run_before_load(before).await;
        }
        page.goto(&server.url("/")).await;
        page.expect("the script of forms", "window.__weaveForms === 1")
            .await;
        Self { server, page, seen }
    }

    fn saves(&self) -> usize {
        let url = self.server.url("/save");
        let posts = self.page.posts();
        posts.iter().filter(|post| post.url == url).count()
    }

    /// Fills the urlencoded form with `size` bytes of text, or the other one
    /// with a file of `size` bytes, and sends it. Waits for the action.
    async fn send(&self, multipart: bool, size: usize) {
        let runs = self.seen.runs().len();
        let button = if multipart {
            self.page
                .eval(&format!(
                    "(() => {{ const data = new DataTransfer(); \
                     data.items.add(new File(['x'.repeat({size})], 'a.txt', \
                     {{type: 'text/plain'}})); \
                     document.getElementById('file').files = data.files; }})()"
                ))
                .await;
            "#attach"
        } else {
            self.page
                .eval(&format!(
                    "document.getElementById('text').value = 'x'.repeat({size}); 0"
                ))
                .await;
            "#send"
        };
        self.page.click(button).await;
        let seen = self.seen.clone();
        until("the action", move || seen.runs().len() > runs).await;
    }

    /// Starts a page load that gets 204, and waits until the browser had the
    /// time to act on it.
    async fn load_nothing(&self) {
        self.page.eval("location.assign('/nothing'); 0").await;
        let empty = self.seen.empty.clone();
        until("the load", move || empty.load(Ordering::SeqCst) == 1).await;
        pause().await;
    }

    /// The answer of the action is shown, it ran one time with `size` bytes,
    /// and the page sent one post.
    async fn answered(&self, size: usize) {
        self.seen.gate.add_permits(1);
        self.page
            .wait_for(
                "the answer",
                "document.querySelector('h1').textContent === 'Saved'",
            )
            .await;
        self.once(size).await;
    }

    async fn once(&self, size: usize) {
        pause().await;
        assert_eq!(self.seen.runs(), [size]);
        self.page.ensure(self.saves() == 1, "one post").await;
        let violations = self.page.violations();
        assert!(violations.is_empty(), "{violations:?}");
    }

    async fn says_network(&self) {
        self.page
            .wait_for(
                "the error state",
                "document.querySelector('form[data-weave-error=\"network\"]')",
            )
            .await;
    }
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_page_load_that_keeps_the_page_does_not_end_a_post() {
    for (name, layout) in LAYOUTS {
        for multipart in [false, true] {
            println!("{name}, multipart: {multipart}");
            let run = Run::open(layout, "").await;
            run.send(multipart, 100).await;
            run.load_nothing().await;
            run.answered(100).await;
        }
    }
}

/// On a marked page a click that leaves drops the answer in each browser (ADR
/// 0031, decision 21). The post goes on there too, and no form says `network`.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_click_on_a_link_that_gets_204_does_not_end_a_post() {
    for (name, layout) in LAYOUTS {
        println!("{name}");
        let run = Run::open(layout, "").await;
        run.send(false, 100).await;
        run.page.click("#nothing").await;
        let empty = run.seen.empty.clone();
        // On a marked page the script asks first, and the browser loads it then.
        until("the load", move || empty.load(Ordering::SeqCst) >= 1).await;
        pause().await;
        if name == "plain" {
            run.answered(100).await;
            continue;
        }
        run.seen.gate.add_permits(1);
        run.page
            .wait_for(
                "the end of the post",
                "!document.querySelector('form[aria-busy]')",
            )
            .await;
        run.page
            .expect(
                "no error state",
                "!document.querySelector('form[data-weave-error]')",
            )
            .await;
        assert_eq!(run.seen.done.load(Ordering::SeqCst), 1);
        run.once(100).await;
    }
}

/// The largest body that `keepalive` takes, and one byte more, which is sent
/// without it and so ends in Firefox as before.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_largest_body_goes_on_and_one_byte_more_is_sent_as_before() {
    for (name, layout) in LAYOUTS {
        for over in [0, 1] {
            println!("{name}, {over} over");
            let size = QUOTA - NAME + over;
            let run = Run::open(layout, "").await;
            run.send(false, size).await;
            let posts = run.page.posts();
            assert_eq!(posts[0].body.as_ref().map(String::len), Some(QUOTA + over));
            run.load_nothing().await;
            if over == 1 && firefox() {
                run.says_network().await;
                run.once(size).await;
            } else {
                run.answered(size).await;
            }
        }
    }
}

/// The boundary of a multipart body has no fixed length, so these sizes are not
/// at the limit: one is well inside of it, and one is over it.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_form_with_a_file_goes_on_when_its_body_fits() {
    for (name, layout) in LAYOUTS {
        for size in [60_000, QUOTA] {
            println!("{name}, {size}");
            let run = Run::open(layout, "").await;
            run.send(true, size).await;
            run.load_nothing().await;
            if size == QUOTA && firefox() {
                run.says_network().await;
                run.once(size).await;
            } else {
                run.answered(size).await;
            }
        }
    }
}

/// A wrapper of `fetch`, as an error reporter has one. It passes a rejection on
/// some microtasks later.
const WRAPPER: &str = "const real = fetch.bind(window); \
    window.fetch = async (...all) => { \
        try { return await real(...all).then(answer => answer, error => { throw error }) } \
        catch (error) { throw error } \
    };";

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_post_over_the_quota_succeeds_and_runs_one_time() {
    let used = format!(
        "fetch('/hold', {{method: 'POST', body: 'x'.repeat({QUOTA}), keepalive: true}})\
         .catch(() => {{}}); 0"
    );
    for (name, layout) in LAYOUTS {
        for before in ["", WRAPPER] {
            for (what, fill, multipart, size) in [
                ("a used quota", true, false, 100),
                ("a used quota", true, true, 100),
                ("a large text", false, false, 200_000),
                ("a large file", false, true, 200_000),
            ] {
                println!("{name}, {what}, wrapper: {}", !before.is_empty());
                let run = Run::open(layout, before).await;
                if fill {
                    run.page.eval(&used).await;
                    run.page.wait_for_requests("/hold", 1).await;
                    run.page
                        .expect(
                            "no room for one more byte",
                            "fetch('/hold', {method: 'POST', body: 'x', keepalive: true})\
                             .then(() => false, () => true)",
                        )
                        .await;
                }
                run.send(multipart, size).await;
                run.answered(size).await;
            }
        }
    }
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn only_firefox_sends_with_keepalive() {
    let note = "window.sent = []; const real = fetch.bind(window); \
        const listen = addEventListener.bind(window); \
        window.addEventListener = (type, run, options) => { \
            if (type === 'pagehide') window.kept = options?.signal ?? 'none'; \
            listen(type, run, options) }; \
        window.fetch = (address, options) => { \
            window.signal = options.signal; \
            sent.push(!!options.keepalive); return real(address, options) };";
    for (name, layout) in LAYOUTS {
        println!("{name}");
        let run = Run::open(layout, note).await;
        run.send(false, 100).await;
        run.answered(100).await;
        run.page
            .expect(
                "one call, with `keepalive` in Firefox",
                &format!("JSON.stringify(sent) === '[{}]'", firefox()),
            )
            .await;
        // The signal of a post removes its `pagehide` listener, which would
        // keep the fields and the files of each post.
        run.page
            .expect(
                "no listener of the post",
                &format!("signal.aborted === {}", firefox()),
            )
            .await;
        // Chromium has no such listener of the post.
        let kept = if firefox() {
            "window.kept === signal"
        } else {
            "window.kept !== signal"
        };
        run.page.expect("the listener of the post", kept).await;
    }
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_page_that_is_left_ends_its_post() {
    for (name, layout) in LAYOUTS {
        println!("{name}");
        let run = Run::open(layout, "").await;
        run.send(false, 100).await;
        run.page.goto(&run.server.url("/other")).await;
        // Chromium can keep the page that was left, with its request.
        if firefox() {
            let dropped = run.seen.dropped.clone();
            until("the dropped action", move || {
                dropped.load(Ordering::SeqCst) == 1
            })
            .await;
            run.seen.gate.add_permits(1);
            pause().await;
            assert_eq!(run.seen.done.load(Ordering::SeqCst), 0);
        }
        run.once(100).await;
    }
}

/// The post goes on while the load of Back is on its way, in each browser. The
/// page of Back is what stays.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn back_while_a_post_is_on_its_way_shows_the_page_of_back() {
    let run = Run::open(plain, "").await;
    run.page.goto(&run.server.url("/save")).await;
    run.page
        .eval("history.pushState(null, '', '/?later'); 0")
        .await;
    run.send(false, 100).await;
    run.page.mark_window().await;
    run.seen.slow.store(true, Ordering::SeqCst);
    run.page.eval("history.back()").await;
    // The `popstate` starts the load in a task of its own.
    pause().await;
    run.seen.gate.add_permits(1);
    let done = run.seen.done.clone();
    until("the answer", move || done.load(Ordering::SeqCst) == 1).await;
    pause().await;
    run.seen.slow.store(false, Ordering::SeqCst);
    run.seen.pages.add_permits(10);
    run.page
        .wait_for(
            "the page of Back",
            "document.readyState === 'complete' && location.pathname === '/save' \
             && document.querySelector('h1').textContent === 'Home'",
        )
        .await;
    run.page
        .ensure(!run.page.window_is_marked().await, "a new document")
        .await;
    run.once(100).await;
}

/// A request with `keepalive` goes past the service worker in Firefox, so a
/// page that one controls sends as before.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_service_worker_of_the_page_still_gets_the_post() {
    for (name, layout) in LAYOUTS {
        println!("{name}");
        let run = Run::open(layout, "").await;
        run.page
            .eval("navigator.serviceWorker.register('/worker.js'); 0")
            .await;
        run.page
            .wait_for("the worker", "navigator.serviceWorker.controller")
            .await;
        run.page.click("#send").await;
        run.page
            .wait_for(
                "the answer of the worker",
                "document.querySelector('h1').textContent === 'From the worker'",
            )
            .await;
        assert_eq!(run.seen.runs(), [0; 0]);
    }
}

/// The limit of 60 seconds, which the test makes short.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_post_without_an_answer_ends_at_the_time_limit() {
    let short = "const later = setTimeout.bind(window); \
        window.setTimeout = (run, time, ...more) => \
            later(run, time === 60000 ? 2000 : time, ...more);";
    for (name, layout) in LAYOUTS {
        println!("{name}");
        let run = Run::open(layout, short).await;
        run.send(false, 100).await;
        run.says_network().await;
        let dropped = run.seen.dropped.clone();
        until("the dropped action", move || {
            dropped.load(Ordering::SeqCst) == 1
        })
        .await;
        run.once(100).await;
    }
}

/// A port in front of the server, which can lose a post or refuse all.
struct Front {
    url: String,
    /// The posts that it read and did not answer.
    lost: Arc<AtomicUsize>,
    task: JoinHandle<()>,
}

impl Front {
    /// The posts to `/save` do not reach the server: the connection is closed.
    async fn start(behind: &TestServer) -> Self {
        let server = behind.url("").trim_start_matches("http://").to_owned();
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
        let url = format!("http://{}", listener.local_addr().expect("an address"));
        let lost = Arc::new(AtomicUsize::new(0));
        let count = lost.clone();
        let task = tokio::spawn(async move {
            let mut open = JoinSet::new();
            while let Ok((browser, _)) = listener.accept().await {
                open.spawn(pass(browser, server.clone(), count.clone()));
            }
        });
        Self { url, lost, task }
    }

    /// From now on the port refuses each connection, and the open ones end.
    async fn close(self) {
        self.task.abort();
        let _ = self.task.await;
    }
}

async fn pass(mut browser: TcpStream, server: String, lost: Arc<AtomicUsize>) {
    let Ok(mut server) = TcpStream::connect(server).await else {
        return;
    };
    let (mut from_browser, mut to_browser) = browser.split();
    let (mut from_server, mut to_server) = server.split();
    let there = async {
        let mut bytes = [0; 4096];
        while let Ok(count @ 1..) = from_browser.read(&mut bytes).await {
            if bytes[..count].starts_with(b"POST /save") {
                lost.fetch_add(1, Ordering::SeqCst);
                return;
            }
            if to_server.write_all(&bytes[..count]).await.is_err() {
                return;
            }
        }
    };
    tokio::select! {
        () = there => {}
        _ = tokio::io::copy(&mut from_server, &mut to_browser) => {}
    }
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_lost_or_refused_connection_shows_the_error_and_is_not_sent_again() {
    for (name, layout) in LAYOUTS {
        for refused in [false, true] {
            println!("{name}, refused: {refused}");
            let seen = Seen::default();
            // A browser sends a post again by itself when a connection that
            // it used before closes without an answer. So none is used twice.
            let closes = app(layout, &seen).layer(axum::middleware::map_response(
                async |mut answer: axum::response::Response| {
                    let close = axum::http::HeaderValue::from_static("close");
                    answer.headers_mut().insert("connection", close);
                    answer
                },
            ));
            let server = TestServer::start(closes).await;
            let front = Front::start(&server).await;
            let page = Page::open().await;
            let url = front.url.clone();
            page.goto(&format!("{url}/")).await;
            page.expect("the script of forms", "window.__weaveForms === 1")
                .await;
            let lost = front.lost.clone();
            let front = if refused {
                front.close().await;
                None
            } else {
                Some(front)
            };
            page.click("#send").await;
            page.wait_for(
                "the error state",
                "document.querySelector('form[data-weave-error=\"network\"]')",
            )
            .await;
            pause().await;
            assert_eq!(page.posts().len(), 1, "one call of the script");
            // Chromium itself can send a post again when its connection closes
            // without an answer. That is not a second call of the script.
            let lost = lost.load(Ordering::SeqCst);
            if firefox() || refused {
                assert_eq!(lost, usize::from(!refused), "lost");
            } else {
                assert!(lost >= 1, "lost");
            }
            assert_eq!(seen.runs(), [0; 0]);
            drop(front);
        }
    }
}
