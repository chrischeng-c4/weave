//! What the browser reports: requests, the status, the console and the
//! violations. And what a test can do to a page: hold a request, turn its
//! scripts off, and write with an input method. `WEAVE_BROWSER` chooses the
//! browser.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::extract::DefaultBodyLimit;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{Html, IntoResponse, Redirect};
use axum::routing::{get, post};
use serde_json::json;
use weave_browser_test::{Page, PostRule, Request, TestServer};

const HTML: &str = r#"<!doctype html><title>Record</title><link rel="icon" href="data:,">
<link rel="stylesheet" href="/style.css">
<form method="post" action="/save"><input id="line" name="line"><button id="send">Send</button></form>
<p id="out">none</p>
<script src="/script.js"></script>"#;

/// An event stream with one event. It stays open.
fn stream() -> impl IntoResponse {
    let events = futures_util::stream::unfold(true, async |first| {
        if !first {
            std::future::pending::<()>().await;
        }
        Some((Ok::<_, std::io::Error>("data: 1\n\n"), false))
    });
    (
        [(header::CONTENT_TYPE, "text/event-stream")],
        Body::from_stream(events),
    )
}

/// A page that is there, and whose end never comes. A page with a part that
/// still loads is like this.
fn open_page() -> impl IntoResponse {
    let start = format!(
        "<!doctype html><meta charset='utf-8'><link rel='icon' href='data:,'>\
         <p id='part'>part</p><!--{}-->",
        "x".repeat(4000)
    );
    let parts = futures_util::stream::unfold(Some(start), async |start| match start {
        Some(start) => Some((Ok::<_, std::io::Error>(start), None)),
        None => std::future::pending().await,
    });
    (
        [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
        Body::from_stream(parts),
    )
}

/// The page, and the bodies that the server got.
async fn open() -> (TestServer, Page, Arc<Mutex<Vec<String>>>) {
    let bodies = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&bodies);
    let save = move |body: String| async move {
        seen.lock().unwrap().push(body);
        Html("saved")
    };
    let router = Router::new()
        .route("/", get(async || Html(HTML)))
        .route(
            "/style.css",
            get(async || ([(header::CONTENT_TYPE, "text/css")], "p { color: green }")),
        )
        .route(
            "/script.js",
            get(async || {
                (
                    [(header::CONTENT_TYPE, "text/javascript")],
                    "document.getElementById('out').textContent = 'ran'",
                )
            }),
        )
        .route("/save", post(save.clone()).put(save.clone()).delete(save))
        .layer(DefaultBodyLimit::disable())
        .route("/moved", get(async || Redirect::to("/there")))
        .route("/there", get(async || Html("<title>There</title>")))
        .route("/gone", get(async || (StatusCode::NOT_FOUND, Html("gone"))))
        .route("/never", get(async || std::future::pending::<()>().await))
        .route("/stream", get(async || stream()))
        .route("/open", get(async || open_page()))
        .route("/empty", get(async || StatusCode::NO_CONTENT))
        .route("/form", post(async || Redirect::to("/there")))
        .route("/to-never", get(async || Redirect::to("/never")))
        .route("/to-open", get(async || Redirect::to("/open")));
    let server = TestServer::start(router).await;
    let page = Page::open().await;
    page.goto(&server.url("/")).await;
    (server, page, bodies)
}

fn find<'a>(requests: &'a [Request], path: &str) -> &'a Request {
    requests
        .iter()
        .find(|request| request.url.ends_with(path))
        .unwrap_or_else(|| panic!("no request to {path}: {requests:?}"))
}

/// Waits for `count` lines in the console, and a moment for one too many.
async fn console_of(page: &Page, count: usize) -> Vec<String> {
    let end = tokio::time::Instant::now() + Duration::from_secs(10);
    while page.console().len() < count && tokio::time::Instant::now() < end {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    let console = page.console();
    assert_eq!(console.len(), count, "{console:#?}");
    console
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_request_has_its_parts() {
    let (server, page, _) = open().await;
    page.eval(
        "fetch('/save?a=1', { method: 'PUT', body: 'täxt', headers: { 'X-Test': 'yes' } })\
         .then(answer => answer.text())",
    )
    .await;
    let requests = page.requests();
    assert_eq!(requests.len(), 4, "{requests:?}");
    let document = &requests[0];
    assert_eq!(
        (&*document.method, &*document.url, &*document.kind),
        ("GET", &*server.url("/"), "Document")
    );
    assert_eq!(document.body, None);
    assert_eq!(find(&requests, "/style.css").kind, "Stylesheet");
    assert_eq!(find(&requests, "/script.js").kind, "Script");
    let put = find(&requests, "/save?a=1");
    assert_eq!(
        (&*put.method, put.body.as_deref(), put.header("x-test")),
        ("PUT", Some("täxt"), Some("yes"))
    );
    assert!(matches!(&*put.kind, "Fetch" | "XHR"), "{put:?}");
    assert!(page.posts().is_empty());
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_held_request_reaches_the_server_only_after_the_release() {
    let (_server, page, bodies) = open().await;
    page.on_path("/save", PostRule::Hold);
    page.eval(
        "void fetch('/save', { method: 'PUT', body: 'put' }); \
         void fetch('/save', { method: 'POST', body: 'post' })",
    )
    .await;
    page.wait_for_requests("/save", 2).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(*bodies.lock().unwrap(), Vec::<String>::new());
    page.release_requests();
    let end = tokio::time::Instant::now() + Duration::from_secs(10);
    while bodies.lock().unwrap().len() < 2 && tokio::time::Instant::now() < end {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    bodies.lock().unwrap().sort();
    assert_eq!(*bodies.lock().unwrap(), ["post", "put"]);
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_page_gets_the_answer_of_the_test() {
    let (_server, page, bodies) = open().await;
    page.on_path(
        "/save",
        PostRule::Answer {
            status: 422,
            body: "<b>é 中</b>".to_owned(),
        },
    );
    let answer = page
        .eval(
            "fetch('/save', { method: 'POST', body: 'x' }).then(async answer => \
             [answer.status, await answer.text(), answer.headers.get('content-type')])",
        )
        .await;
    assert_eq!(
        answer,
        json!([422, "<b>é 中</b>", "text/html; charset=utf-8"])
    );
    assert!(bodies.lock().unwrap().is_empty());
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_cancelled_request_is_not_one_that_the_test_failed() {
    let (server, page, _) = open().await;
    page.on_path("/save", PostRule::Fail);
    let failed = "fetch('/save', { method: 'POST', body: 'x' }).then(() => 'sent', () => 'failed')";
    assert_eq!(page.eval(failed).await, "failed");
    assert!(page.cancelled().is_empty());

    page.eval(
        "window.stop = new AbortController(); \
         void fetch('/never', { signal: stop.signal }).catch(() => 0); 0",
    )
    .await;
    page.wait_for_requests("/never", 1).await;
    assert!(page.cancelled().is_empty());
    page.eval("stop.abort()").await;
    page.wait_for_cancelled(1).await;
    let cancelled = page.cancelled();
    assert_eq!(cancelled.len(), 1, "{cancelled:?}");
    assert_eq!(cancelled[0].url, server.url("/never"));
}

/// The page can stop a request that never left the browser. It must not need the
/// release to show it.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_held_request_that_the_page_stops_is_cancelled_at_once() {
    let (server, page, bodies) = open().await;
    page.on_path("/save", PostRule::Hold);
    page.on_path("/stream", PostRule::Hold);
    page.eval(
        "window.stop = new AbortController(); \
         void fetch('/save', { method: 'POST', body: 'x', signal: stop.signal }).catch(() => 0); \
         window.source = new EventSource('/stream'); 0",
    )
    .await;
    page.wait_for_requests("/save", 1).await;
    page.wait_for_requests("/stream", 1).await;
    assert!(page.cancelled().is_empty());
    page.eval("stop.abort()").await;
    page.wait_for_cancelled(1).await;
    assert_eq!(page.cancelled()[0].url, server.url("/save"));
    assert_eq!(page.cancelled()[0].body.as_deref(), Some("x"));
    page.eval("source.close()").await;
    page.wait_for_cancelled(2).await;
    page.release_requests();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(page.cancelled().len(), 2, "the release changes nothing");
    assert!(bodies.lock().unwrap().is_empty());
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_closed_event_source_is_cancelled_and_an_open_one_is_not() {
    let (server, page, _) = open().await;
    let open = "new Promise(done => { window.source = new EventSource('/stream?SIDE'); \
                source.onmessage = () => done(1); })";
    page.eval(&open.replace("SIDE", "closed")).await;
    page.eval("source.close()").await;
    page.wait_for_cancelled(1).await;
    assert_eq!(page.cancelled()[0].url, server.url("/stream?closed"));
    assert_eq!(page.cancelled()[0].kind, "XHR");
    // Only what a script stopped counts, and not what ends with the page.
    page.eval(&open.replace("SIDE", "open")).await;
    page.goto(&server.url("/there")).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let cancelled = page.cancelled();
    assert_eq!(cancelled.len(), 1, "{cancelled:?}");
}

/// The driver reads a body with a command of its own. A request after it must
/// not come first.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_requests_are_in_the_order_of_the_page() {
    let (server, page, _) = open().await;
    let before = page.requests().len();
    page.eval(
        "for (let at = 0; at < 5; at++) { \
             void fetch(`/save?with=${at}`, { method: 'POST', body: 'x'.repeat(100000) }); \
             void fetch(`/save?without=${at}`, { method: 'DELETE' }); \
         }",
    )
    .await;
    page.wait_for_requests("/save", 10).await;
    let sent: Vec<String> = page.requests()[before..]
        .iter()
        .map(|request| request.url.clone())
        .collect();
    let wanted: Vec<String> = (0..5)
        .flat_map(|at| [format!("/save?with={at}"), format!("/save?without={at}")])
        .map(|path| server.url(&path))
        .collect();
    assert_eq!(sent, wanted);
}

/// Chromium tells of a request without a body sooner than of one with a body.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_request_with_a_body_keeps_its_place() {
    let (_server, page, _) = open().await;
    let before = page.requests().len();
    for round in 1..=12 {
        page.eval(
            "for (let at = 0; at < 5; at++) { \
                 void fetch(`/save?${at}`, { method: 'POST', body: 'x' }); \
                 void fetch(`/there?${at}`); \
             }",
        )
        .await;
        page.wait_for_requests("/save", round * 5).await;
        page.wait_for_requests("/there", round * 5).await;
    }
    let requests = page.requests();
    let sent: Vec<&str> = requests[before..]
        .iter()
        .map(|request| request.url.rsplit('/').next().unwrap())
        .collect();
    for round in sent.chunks(10) {
        let wanted: Vec<String> = (0..5)
            .flat_map(|at| [format!("save?{at}"), format!("there?{at}")])
            .collect();
        assert_eq!(round, wanted);
    }
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_url_of_a_request_has_no_fragment() {
    let (server, page, _) = open().await;
    page.goto(&server.url("/there?a=1#top")).await;
    page.eval("fetch('/gone#part').then(answer => answer.text())")
        .await;
    let urls: Vec<String> = page.requests().into_iter().map(|sent| sent.url).collect();
    assert!(urls.contains(&server.url("/there?a=1")), "{urls:?}");
    assert!(urls.contains(&server.url("/gone")), "{urls:?}");
    page.expect("the page has it", "location.hash === '#top'")
        .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_beacon_has_its_kind_and_a_large_body_is_there() {
    let (_server, page, bodies) = open().await;
    page.eval("navigator.sendBeacon('/save?beacon', 'left')")
        .await;
    page.wait_for_posts(1).await;
    let beacon = page.posts().remove(0);
    assert_eq!(
        (&*beacon.kind, beacon.body.as_deref()),
        ("Ping", Some("left"))
    );
    // More than one message of a socket can usually have.
    let size = 21_000_000;
    page.eval(&format!(
        "fetch('/save?large', {{ method: 'POST', body: 'x'.repeat({size}) }})\
         .then(answer => answer.text())"
    ))
    .await;
    assert_eq!(page.posts()[1].body.as_ref().map(String::len), Some(size));
    assert_eq!(bodies.lock().unwrap()[1].len(), size);
    assert_eq!(page.console(), Vec::<String>::new());
}

/// The forms of Weave send with `keepalive` in Firefox, so a test must see and
/// rule such a request as each other one (issue 236).
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_request_with_keepalive_is_in_the_record_and_has_its_rule() {
    let (_server, page, bodies) = open().await;
    let send = "window.sent = fetch('/save', { method: 'POST', body: 'kept', keepalive: true })\
         .then(() => 'answered', () => 'failed'); 0";
    page.eval(send).await;
    page.wait_for_posts(1).await;
    page.wait_for("the answer", "sent.then(end => end === 'answered')")
        .await;
    page.on_post(PostRule::Fail);
    page.eval(send).await;
    page.wait_for_posts(2).await;
    assert_eq!(page.eval("sent").await, "failed");
    page.on_post(PostRule::Hold);
    page.eval(send).await;
    page.wait_for_posts(3).await;
    page.release_posts();
    assert_eq!(page.eval("sent").await, "answered");
    assert_eq!(page.posts()[0].body.as_deref(), Some("kept"));
    assert_eq!(*bodies.lock().unwrap(), ["kept", "kept"]);
}

/// A stylesheet that the browser still has is no request.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_file_from_the_memory_is_no_request() {
    let asked = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&asked);
    let router = Router::new()
        .route(
            "/",
            get(async || {
                Html(
                    "<!doctype html><title>Cached</title><link rel=\"icon\" href=\"data:,\">\
                     <link rel=\"stylesheet\" href=\"/kept.css\"><p>text</p>",
                )
            }),
        )
        .route(
            "/kept.css",
            get(async move || {
                seen.fetch_add(1, Ordering::Relaxed);
                (
                    [
                        (header::CONTENT_TYPE, "text/css"),
                        (header::CACHE_CONTROL, "max-age=1000"),
                    ],
                    "p { color: green }",
                )
            }),
        );
    let server = TestServer::start(router).await;
    let page = Page::open().await;
    page.goto(&server.url("/")).await;
    page.goto(&server.url("/")).await;
    let requests = page.requests();
    let sheets = requests.iter().filter(|sent| sent.kind == "Stylesheet");
    assert_eq!(sheets.count(), 1, "{requests:?}");
    assert_eq!(asked.load(Ordering::Relaxed), 1);
    assert!(
        requests.iter().all(|sent| sent.url.starts_with("http")),
        "{requests:?}"
    );
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_status_is_the_one_of_the_last_page() {
    let (server, page, _) = open().await;
    assert_eq!(page.status(), Some(200));
    page.goto(&server.url("/gone")).await;
    assert_eq!(page.status(), Some(404));
    page.goto(&server.url("/moved")).await;
    page.expect("the end of the redirect", "location.pathname === '/there'")
        .await;
    assert_eq!(page.status(), Some(200));
    page.eval("fetch('/gone').then(answer => answer.text())")
        .await;
    assert_eq!(page.status(), Some(200), "a fetch does not change it");
}

/// The browser asks if its copy is still right, and the server says yes with
/// 304. The page has the status of the copy. A frame has its own status.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_copy_and_a_frame_do_not_change_the_status() {
    let kept = |status: StatusCode| {
        get(async move |headers: HeaderMap| {
            if headers.contains_key(header::IF_NONE_MATCH) {
                return StatusCode::NOT_MODIFIED.into_response();
            }
            let kept = [(header::ETAG, "\"1\""), (header::CACHE_CONTROL, "no-cache")];
            let body = "<!doctype html><link rel='icon' href='data:,'>kept";
            (status, kept, Html(body)).into_response()
        })
    };
    let frame = "<!doctype html><link rel='icon' href='data:,'><iframe src='/none'></iframe>";
    let none = get(async || (StatusCode::NOT_FOUND, Html("none")));
    let router = Router::new()
        .route("/", kept(StatusCode::OK))
        .route("/lost", kept(StatusCode::NOT_FOUND))
        .route("/none", none)
        .route("/frame", get(async move || Html(frame)));
    let server = TestServer::start(router).await;
    let page = Page::open().await;
    page.goto(&server.url("/")).await;
    page.goto(&server.url("/")).await;
    assert_eq!(page.status(), Some(200));
    page.reload().await;
    assert_eq!(page.status(), Some(200));
    page.goto(&server.url("/lost")).await;
    page.goto(&server.url("/lost")).await;
    assert_eq!(page.status(), Some(404));
    page.goto(&server.url("/frame")).await;
    page.wait_for_requests("/none", 1).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(page.status(), Some(200));
}

/// A page can go to another one before the first one answers.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_page_load_that_another_one_replaces_is_cancelled() {
    let (server, page, _) = open().await;
    let twice = "location.href = '/never'; \
                 setTimeout(() => location.href = '/there', 300); 0";
    page.eval(twice).await;
    page.wait_for_cancelled(1).await;
    assert_eq!(page.cancelled()[0].url, server.url("/never"));
    page.goto(&server.url("/")).await;
    page.on_path("/never", PostRule::Hold);
    page.eval(twice).await;
    page.wait_for_cancelled(2).await;
    assert_eq!(page.cancelled()[1].url, server.url("/never"));
}

/// Firefox stops the requests of a page that is left. The page did not, so they
/// do not count, also not for a moment.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_request_that_ends_with_its_page_is_never_cancelled() {
    let (server, page, _) = open().await;
    for _ in 0..3 {
        page.goto(&server.url("/")).await;
        page.eval("for (let at = 0; at < 4; at++) void fetch('/never?' + at); 0")
            .await;
        page.wait_for_requests("/never", 4).await;
        page.eval("location.href = '/there'; 0").await;
        let end = tokio::time::Instant::now() + Duration::from_millis(500);
        while tokio::time::Instant::now() < end {
            assert!(page.cancelled().is_empty(), "{:?}", page.cancelled());
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        page.goto(&server.url("/")).await;
    }
}

/// The same for each other kind of request, and for each way to another page.
/// Firefox names another reason for them, and uses the same names when the page
/// itself stops one.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn no_kind_of_request_is_cancelled_by_leaving_its_page() {
    const WORKER: &str = "new Worker(URL.createObjectURL(new Blob([\
        `fetch('${location.origin}/never?worker')`])))";
    for leave in [
        "location.href = '/there'; 0",
        "location.reload(); 0",
        "history.back(); 0",
    ] {
        let (server, page, _) = open().await;
        page.goto(&server.url("/there")).await;
        page.goto(&server.url("/")).await;
        page.eval(&format!(
            "window.old = [new Image(), new EventSource('/never?stream'), {WORKER}]; \
             old[0].src = '/never?image'; void fetch('/never?fetch'); 0"
        ))
        .await;
        page.wait_for_requests("/never", 4).await;
        page.eval(leave).await;
        page.wait_for("the other page", "!window.old").await;
        let end = tokio::time::Instant::now() + Duration::from_millis(600);
        while tokio::time::Instant::now() < end {
            assert!(
                page.cancelled().is_empty(),
                "{leave} {:?}",
                page.cancelled()
            );
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    }
}

/// These are the reasons of the test before, but the page stays.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn what_the_page_itself_stops_is_cancelled() {
    let (_server, page, _) = open().await;
    page.eval(
        "window.image = new Image(); image.src = '/never?image'; \
         window.frame = document.createElement('iframe'); frame.src = '/never?frame'; \
         document.body.append(frame); 0",
    )
    .await;
    page.wait_for_requests("/never", 2).await;
    page.eval("image.src = 'data:,'; 0").await;
    page.wait_for_cancelled(1).await;
    page.eval("frame.remove(); 0").await;
    page.wait_for_cancelled(2).await;
    page.eval("void fetch('/never?stop').catch(() => {}); 0")
        .await;
    page.wait_for_requests("/never", 3).await;
    page.eval("window.stop(); 0").await;
    page.wait_for_cancelled(3).await;
}

/// An image that a browser has to confirm with the server each time.
async fn confirmed_image(headers: HeaderMap) -> impl IntoResponse {
    let kept = [
        (header::ETAG, "\"1\""),
        (header::CACHE_CONTROL, "no-cache"),
        (header::CONTENT_TYPE, "image/svg+xml"),
    ];
    let image = "<svg xmlns='http://www.w3.org/2000/svg' width='9' height='9'/>";
    if headers.contains_key(header::IF_NONE_MATCH) {
        (StatusCode::NOT_MODIFIED, kept, "")
    } else {
        (StatusCode::OK, kept, image)
    }
}

/// Firefox stops such a request itself after its end. The page did not.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn what_the_server_ends_is_not_cancelled() {
    const EVENTS: [(header::HeaderName, &str); 1] = [(header::CONTENT_TYPE, "text/event-stream")];
    const EVENT: &str = "retry: 100\ndata: 1\n\n";
    let cut = || {
        let parts = futures_util::stream::unfold(true, async |first| {
            if first {
                return Some((Ok(EVENT), false));
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
            Some((Err(std::io::Error::other("cut")), false))
        });
        Body::from_stream(parts)
    };
    let router = Router::new()
        .route(
            "/",
            get(async || {
                Html(
                    "<!doctype html><link rel='icon' href='data:,'><img src='/image.svg'>\
                     <p style='background: url(/back.svg)'>text</p>",
                )
            }),
        )
        .route("/image.svg", get(confirmed_image))
        .route("/back.svg", get(confirmed_image))
        .route("/once", get(async || (EVENTS, EVENT)))
        .route("/cut", get(async move || (EVENTS, cut())))
        .route("/text", get(async || Html("no video")));
    let server = TestServer::start(router).await;
    let page = Page::open().await;
    for round in 1..=3 {
        page.goto(&server.url("/")).await;
        page.wait_for_requests("/image.svg", round).await;
        page.wait_for_requests("/back.svg", round).await;
    }
    page.eval(
        "window.once = new EventSource('/once'); window.cut = new EventSource('/cut'); \
         window.video = document.createElement('video'); video.src = '/text'; \
         document.body.append(video); 0",
    )
    .await;
    page.wait_for_requests("/once", 3).await;
    page.wait_for_requests("/cut", 3).await;
    page.wait_for_requests("/text", 1).await;
    // The browser waits for the next try. There is no request to stop.
    page.eval("once.onerror = () => once.close(); cut.onerror = () => cut.close(); 0")
        .await;
    page.wait_for("the end", "once.readyState + cut.readyState === 4")
        .await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(page.cancelled().is_empty(), "{:?}", page.cancelled());
}

/// The end of such a page did not come yet, but nobody leaves it.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_page_that_still_loads_can_stop_a_request_and_can_be_left() {
    let part = "Boolean(document.querySelector('#part'))";
    for leave in ["location.href = '/there'; 0", "location.reload(); 0"] {
        let (_server, page, _) = open().await;
        page.eval("location.href = '/open'; 0").await;
        page.wait_for("the first part", part).await;
        page.eval(
            "window.old = new Image(); old.src = '/never?image'; \
             window.frame = document.createElement('iframe'); frame.src = '/never?frame'; \
             document.body.append(frame); 0",
        )
        .await;
        page.wait_for_requests("/never", 2).await;
        page.eval("old.src = 'data:,'; 0").await;
        page.wait_for_cancelled(1).await;
        page.eval("frame.remove(); 0").await;
        page.wait_for_cancelled(2).await;
        page.eval(leave).await;
        page.wait_for("the other page", "!window.old").await;
        tokio::time::sleep(Duration::from_millis(500)).await;
        let cancelled = page.cancelled();
        assert_eq!(cancelled.len(), 2, "{leave} {cancelled:?}");
    }
}

/// Another tab that loads does not mean that this page is left.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn another_tab_that_loads_does_not_hide_a_stop() {
    let (_server, page, _) = open().await;
    page.eval(
        "const link = document.createElement('a'); link.href = '/never?tab'; \
         link.target = '_blank'; link.id = 'link'; link.textContent = 'Open'; \
         document.body.append(link); \
         window.image = new Image(); image.src = '/never?image'; 0",
    )
    .await;
    page.wait_for_requests("/never", 1).await;
    page.click("#link").await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    page.eval("image.src = 'data:,'; 0").await;
    page.wait_for_cancelled(1).await;
}

/// The answer 204 keeps the page. Firefox ends the open requests at the start of
/// the load all the same, and no script did.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_load_that_keeps_the_page_stops_nothing() {
    let (_server, page, _) = open().await;
    for round in 0..8 {
        page.eval(&format!(
            "window.image = new Image(); image.src = '/never?image={round}'; 0"
        ))
        .await;
        page.wait_for_requests("/never", round + 1).await;
        page.eval("location.href = '/empty'; 0").await;
        page.wait_for_requests("/empty", round + 1).await;
        tokio::time::sleep(Duration::from_millis(400)).await;
        let cancelled = page.cancelled();
        let images = cancelled.iter().filter(|one| one.url.contains("image"));
        assert_eq!(images.count(), 0, "{round} {cancelled:?}");
        // The browser opens only a few connections to one server.
        if round % 4 == 3 {
            page.reload().await;
        }
    }
}

/// The rules and the stops are also for the request that follows a redirect.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_request_after_a_redirect_is_as_each_other() {
    let (server, page, _) = open().await;
    page.on_path("/never", PostRule::Hold);
    page.eval(
        "window.image = new Image(); image.src = '/to-never'; \
         window.call = new XMLHttpRequest(); call.open('GET', '/to-never'); call.send(); \
         window.source = new EventSource('/to-never'); 0",
    )
    .await;
    page.wait_for_requests("/never", 3).await;
    page.eval("image.src = 'data:,'; call.abort(); source.close(); 0")
        .await;
    page.wait_for_cancelled(3).await;
    page.eval("location.href = '/to-never'; setTimeout(() => location.href = '/there', 300); 0")
        .await;
    page.wait_for_cancelled(4).await;
    page.release_requests();

    // A form, whose answer sends the browser to a page that cannot be reached.
    page.goto(&server.url("/")).await;
    page.on_path("/there", PostRule::Fail);
    page.eval("document.querySelector('form').action = '/form'; 0")
        .await;
    page.click("#send").await;
    page.wait_for("the next page", "!document.querySelector('#line')")
        .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_page_after_a_redirect_that_still_loads_can_be_left() {
    let (_server, page, _) = open().await;
    page.eval("location.href = '/to-open'; 0").await;
    page.wait_for("the first part", "Boolean(document.querySelector('#part'))")
        .await;
    page.eval("history.back(); 0").await;
    page.wait_for(
        "the page before",
        "Boolean(document.querySelector('#line'))",
    )
    .await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(page.cancelled().is_empty(), "{:?}", page.cancelled());
}

/// A person must confirm that a form goes to the server again. A test did.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_reload_sends_the_form_again() {
    let router = Router::new().route(
        "/",
        get(async || Html(HTML)).post(async || (StatusCode::UNPROCESSABLE_ENTITY, Html(HTML))),
    );
    let server = TestServer::start(router).await;
    let page = Page::open().await;
    page.goto(&server.url("/")).await;
    page.eval("document.querySelector('form').action = '/'; 0")
        .await;
    page.click("#send").await;
    page.wait_for_posts(1).await;
    page.wait_for(
        "the answer",
        "document.querySelector('form').action.endsWith('/save')",
    )
    .await;
    page.reload().await;
    page.wait_for_posts(2).await;
    assert_eq!(page.status(), Some(422));
    page.eval("location.reload(); 0").await;
    page.wait_for_posts(3).await;
}

/// A key of an input method is a key too. Firefox drops it, so the test must not
/// go on as if the page got it.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_key_in_a_composition_is_not_lost_without_a_word() {
    let (_server, page, _) = open().await;
    page.eval("window.keys = []; line.onkeydown = event => keys.push(event.isComposing); 0")
        .await;
    page.click("#line").await;
    page.compose("ㄋ").await;
    let page = Arc::new(page);
    let same = Arc::clone(&page);
    let pressed = tokio::spawn(async move { same.press("Escape").await }).await;
    match pressed {
        Ok(()) => assert_eq!(page.eval("keys").await, json!([true])),
        Err(problem) => {
            let problem = problem.into_panic();
            let problem = problem.downcast_ref::<String>().unwrap();
            assert!(problem.contains("while a composition is open"), "{problem}");
        }
    }
    // After the composition a key works again.
    page.compose("").await;
    page.eval("line.value = ''; 0").await;
    page.press("a").await;
    assert_eq!(page.eval("line.value").await, "a");
}

/// Chromium does not send a request that the page aborts at once. Firefox can
/// have begun it, and then it is cancelled.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_request_that_is_aborted_at_once_does_not_stay_open() {
    let (_server, page, _) = open().await;
    page.eval(
        "for (let at = 0; at < 6; at++) { \
             const stop = new AbortController(); \
             fetch('/never?' + at, { signal: stop.signal }).catch(() => {}); \
             stop.abort(); \
         } 0",
    )
    .await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    let sent = page.requests();
    let sent = sent.iter().filter(|request| request.url.contains("/never"));
    assert_eq!(page.cancelled().len(), sent.count());
}

/// Firefox sends a request again when a service worker saw it and the server
/// cannot be reached. The page sent it once.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_failed_request_with_a_service_worker_is_there_once() {
    const PAGE: &str = "<!doctype html><meta charset='utf-8'><link rel='icon' href='data:,'>\
        <p>Worker</p><script>navigator.serviceWorker.register('/worker.js')</script>";
    const WORKER: &str = "onfetch = () => {}; oninstall = () => skipWaiting(); \
        onactivate = event => event.waitUntil(clients.claim())";
    let script = [(header::CONTENT_TYPE, "text/javascript")];
    let router = Router::new()
        .route("/", get(async || Html(PAGE)))
        .route("/worker.js", get(async move || (script, WORKER)))
        .route("/save", post(async || "saved").get(async || "got"));
    let server = TestServer::start(router).await;
    let page = Page::open().await;
    page.goto(&server.url("/")).await;
    page.wait_for("the worker", "navigator.serviceWorker.controller")
        .await;
    for options in [
        "{ method: 'POST' }",
        "{ method: 'POST', body: 'a' }",
        "{ method: 'GET' }",
    ] {
        let save = format!("fetch('/save', {options}).then(got => got.status, () => 'failed')");
        let before = (page.requests().len(), page.console().len());
        page.on_path("/save", PostRule::Fail);
        assert_eq!(page.eval(&save).await, "failed", "{options}");
        // A second one would come now.
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(page.requests().len(), before.0 + 1, "{options}");
        assert_eq!(page.console().len(), before.1 + 1, "{:?}", page.console());
        // The next one is a request of its own.
        page.release_requests();
        assert_eq!(page.eval(&save).await, 200, "{options}");
        assert_eq!(page.requests().len(), before.0 + 2, "{options}");
    }
}

/// `PostRule::Fail` is a server that cannot be reached, also for a page: the
/// page before it is gone.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_page_load_that_fails_leaves_the_page() {
    for scripts in [true, false] {
        let (server, page, _) = open().await;
        if !scripts {
            page.disable_javascript().await;
            page.goto(&server.url("/")).await;
        }
        page.on_post(PostRule::Fail);
        page.click("#line").await;
        page.insert_text("typed").await;
        page.click("#send").await;
        page.wait_for("the next page", "!document.querySelector('#line')")
            .await;
        assert_eq!(page.posts().len(), 1);
        assert!(page.cancelled().is_empty());
        // The browser shows a page about it, and writes no line.
        assert_eq!(console_of(&page, 0).await, Vec::<String>::new());
    }
}

/// The hops of a redirect are one request for Firefox, and only the first one
/// has the body.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_redirect_in_a_frame_has_no_body() {
    let router = Router::new()
        .route(
            "/",
            get(async || {
                Html(
                    "<!doctype html><link rel='icon' href='data:,'><p>Frame</p>\
                     <form method='post' action='/save' target='frame'><input name='a' value='b'>\
                     <button id='send'>Send</button></form><iframe name='frame'></iframe>",
                )
            }),
        )
        .route("/save", post(async || Redirect::to("/there")))
        .route("/there", get(async || Html("there")));
    let server = TestServer::start(router).await;
    let page = Page::open().await;
    page.goto(&server.url("/")).await;
    page.click("#send").await;
    page.wait_for_requests("/there", 1).await;
    let requests = page.requests();
    assert_eq!(find(&requests, "/save").body.as_deref(), Some("a=b"));
    assert_eq!(find(&requests, "/there").body, None);
}

/// A body does not need to be text. The rules apply to it all the same.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_request_with_a_body_that_is_no_text_is_a_request() {
    let (_server, page, bodies) = open().await;
    page.on_path("/save", PostRule::Hold);
    page.eval(
        "window.sent = fetch('/save', { method: 'POST', \
             body: new Uint8Array([0x61, 0xED, 0xA0, 0x80]) }).then(answer => answer.status); 0",
    )
    .await;
    page.wait_for_posts(1).await;
    let body = page.posts()[0].body.clone().unwrap();
    assert!(body.starts_with('a') && body.len() > 1, "{body:?}");
    assert!(bodies.lock().unwrap().is_empty());
    page.release_requests();
    // `String` of the server refuses the body, but it has the request.
    assert_eq!(page.eval("sent").await, 400);
    assert_eq!(page.console().len(), 1, "{:?}", page.console());
}

/// The socket is no request, so a rule does not hold it.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_web_socket_is_no_request() {
    let (server, page, _) = open().await;
    let before = page.requests().len();
    page.on_path("/there", PostRule::Hold);
    let url = server.url("/there").replace("http:", "ws:");
    let ended =
        format!("new Promise(done => {{ new WebSocket('{url}').onerror = () => done('ended'); }})");
    assert_eq!(page.eval(&ended).await, "ended");
    assert_eq!(page.requests().len(), before, "{:?}", page.requests());
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_console_has_the_problems_of_the_page_and_nothing_else() {
    let (_server, page, _) = open().await;
    page.click("#line").await;
    assert_eq!(page.console(), Vec::<String>::new());
    assert_eq!(page.violations(), Vec::<String>::new());

    page.eval(
        "console.warn('careful', 2, true, null); console.error('bad'); \
         setTimeout(() => { throw new Error('thrown') }); 0",
    )
    .await;
    let end = tokio::time::Instant::now() + Duration::from_secs(10);
    while page.console().len() < 3 && tokio::time::Instant::now() < end {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let console = page.console();
    assert_eq!(console.len(), 3, "{console:?}");
    assert!(
        console[0].starts_with("warning: careful 2 true"),
        "{console:?}"
    );
    assert_eq!(console[1], "error: bad");
    assert!(
        console[2].starts_with("exception: ") && console[2].contains("Error: thrown"),
        "{console:?}"
    );
}

/// A test that asks for an empty console must see a missing file too.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_load_that_failed_is_in_the_console() {
    let (server, page, _) = open().await;
    let line = |problem: &str, path: &str| {
        format!(
            "error: Failed to load resource: {problem} {}",
            server.url(path)
        )
    };
    page.eval("fetch('/gone?a').then(answer => answer.text())")
        .await;
    let gone = "the server responded with a status of 404 (Not Found)";
    assert_eq!(console_of(&page, 1).await, [line(gone, "/gone?a")]);

    // The test fails or answers the request. The name of a problem in the
    // network is the one of the browser.
    page.on_path("/save", PostRule::Fail);
    page.eval("fetch('/save', { method: 'POST', body: 'x' }).catch(() => 0)")
        .await;
    let failed = &console_of(&page, 2).await[1];
    assert!(
        failed.starts_with("error: Failed to load resource: ")
            && failed.ends_with(&server.url("/save")),
        "{failed}"
    );
    page.on_path(
        "/save",
        PostRule::Answer {
            status: 503,
            body: "later".to_owned(),
        },
    );
    page.eval("fetch('/save', { method: 'POST', body: 'x' }).then(answer => answer.text())")
        .await;
    let busy = "the server responded with a status of 503 (Service Unavailable)";
    assert_eq!(console_of(&page, 3).await[2], line(busy, "/save"));

    // A request that the page stops is no problem.
    page.eval(
        "window.stop = new AbortController(); \
         void fetch('/never', { signal: stop.signal }).catch(() => 0); 0",
    )
    .await;
    page.wait_for_requests("/never", 1).await;
    page.eval("stop.abort()").await;
    page.wait_for_cancelled(1).await;
    // Chromium then asks for the icon too.
    page.goto(&server.url("/gone")).await;
    let page_line = line(gone, "/gone");
    let end = tokio::time::Instant::now() + Duration::from_secs(10);
    while !page.console().contains(&page_line) && tokio::time::Instant::now() < end {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let console = page.console();
    assert_eq!(console[3], page_line, "{console:#?}");
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_console_line_has_each_value_once() {
    let (_server, page, _) = open().await;
    page.eval(
        "console.error('before', new Error('inner'), 'after', 7); \
         console.log('list', [1, 2], {}, null, undefined, new Map([[1, 2]]), 3n); \
         console.group('part'); console.groupCollapsed('small'); console.count('times'); \
         console.assert(false, 'wrong'); 0",
    )
    .await;
    let console = console_of(&page, 6).await;
    // Chromium adds the place of the error.
    assert!(
        console[0].starts_with("error: before Error: inner") && console[0].ends_with(" after 7"),
        "{console:#?}"
    );
    assert_eq!(console[0].matches("before").count(), 1, "{console:#?}");
    assert_eq!(
        console[1..],
        [
            "log: list Array(2) Object null undefined Map(1) 3n",
            "startGroup: part",
            "startGroupCollapsed: small",
            "count: times: 1",
            "assert: wrong",
        ]
    );
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_console_line_shows_what_the_value_is() {
    let (_server, page, _) = open().await;
    page.eval(
        "console.log(/a b/gi, document.querySelector('#out'), document.body, document, \
             document.querySelectorAll('p'), document.forms, Promise.resolve(), window, \
             new WeakMap()); \
         console.log(); console.error(); \
         console.group(); console.groupCollapsed(); console.trace(); console.assert(false); \
         console.timeEnd('none'); setTimeout(() => { throw 'a text' }); 0",
    )
    .await;
    let console = console_of(&page, 7).await;
    assert_eq!(
        console[..5],
        [
            "log: /a b/gi p#out body #document NodeList(1) HTMLCollection(1) Promise Window \
             WeakMap",
            "startGroup: console.group",
            "startGroupCollapsed: console.groupCollapsed",
            "trace: console.trace",
            "assert: console.assert",
        ]
    );
    assert!(console[5].starts_with("warning: "), "{console:#?}");
    assert!(
        console[6].starts_with("exception: ") && console[6].ends_with("a text"),
        "{console:#?}"
    );
}

/// A test looks at the console right after it did something.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_console_has_what_the_expression_caused() {
    let (_server, page, _) = open().await;
    page.eval("out.onclick = () => { throw new Error('mine') }; 0")
        .await;
    for round in 1..=10 {
        page.eval("out.click(); 0").await;
        assert_eq!(page.console().len(), round);
    }
}

/// The value of a promise leaves the page before the next listener of the same
/// event runs. That one works for a while and then fails.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_console_has_what_a_busy_page_does_after_the_value() {
    const PAGE: &str = "<!doctype html><meta charset='utf-8'><link rel='icon' href='data:,'>\
        <script>window.work = (time, last) => new Promise(done => {\
        const { port1, port2 } = new MessageChannel();\
        port1.addEventListener('message', () => done(0));\
        port1.addEventListener('message', () => { const end = performance.now() + time;\
        while (performance.now() < end); last(); });\
        port1.start(); port2.postMessage(0); })</script>";
    let policy = [(header::CONTENT_SECURITY_POLICY, "img-src data:")];
    let router = Router::new().route("/", get(async move || (policy, Html(PAGE))));
    let server = TestServer::start(router).await;
    let page = Page::open().await;
    page.goto(&server.url("/")).await;
    let firefox = std::env::var("WEAVE_BROWSER").is_ok_and(|browser| browser == "firefox");
    let mut missed = Vec::new();
    // The last one works for longer than the driver waited before.
    for time in [50, 50, 50, 100, 100, 100, 200, 1300] {
        let before = (page.console().len(), page.violations().len());
        page.eval(&format!(
            "work({time}, () => {{ throw new Error('mine') }})"
        ))
        .await;
        if page.console().len() == before.0 {
            missed.push(format!("exception after {time} ms"));
        }
        page.eval(&format!(
            "work({time}, () => {{ new Image().src = '/{time}.png' }})"
        ))
        .await;
        if page.violations().len() == before.1 {
            missed.push(format!("violation after {time} ms"));
        }
        // In Chromium it can come a moment later, see ADR 0029.
        if firefox {
            let before = page.console().len();
            page.eval(&format!(
                "work({time}, () => {{ Promise.reject(new Error('mine')) }})"
            ))
            .await;
            if page.console().len() == before {
                missed.push(format!("rejection after {time} ms"));
            }
        }
        // What came late does not count for the next one.
        tokio::time::sleep(Duration::from_millis(1500).min(Duration::from_millis(time * 2))).await;
    }
    assert!(missed.is_empty(), "{missed:?}");
}

/// Without the rule the next page takes the place of this one, and the browser
/// does not send the exception. See ADR 0029.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_held_next_page_shows_what_the_handler_does_after_its_start() {
    let (_server, page, _) = open().await;
    page.eval(
        "out.onclick = () => { location.href = '/there'; \
             const end = performance.now() + 50; while (performance.now() < end); \
             throw new Error('mine') }; 0",
    )
    .await;
    page.on_path("/there", PostRule::Hold);
    page.click("#out").await;
    let console = page.console();
    assert_eq!(console.len(), 1, "{console:?}");
    assert!(console[0].contains("mine"), "{console:?}");
    page.release_requests();
    page.wait_for("the next page", "document.title === 'There'")
        .await;
}

/// A part of the page renders, works, and then fails.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_console_has_what_the_page_did_before_the_condition() {
    const PAGE: &str = "<!doctype html><meta charset='utf-8'><link rel='icon' href='data:,'>\
        <p id='out'>none</p><script>window.work = (name, last) => setTimeout(() => {\
        out.textContent = name; const end = performance.now() + 40;\
        while (performance.now() < end); last(); }, 25)</script>";
    let policy = [(header::CONTENT_SECURITY_POLICY, "img-src data:")];
    let router = Router::new().route("/", get(async move || (policy, Html(PAGE))));
    let server = TestServer::start(router).await;
    let page = Page::open().await;
    page.goto(&server.url("/")).await;
    for round in 1..=8 {
        page.eval(&format!(
            "work('throws {round}', () => {{ throw new Error('mine') }}); 0"
        ))
        .await;
        page.wait_for("the text", &format!("out.textContent === 'throws {round}'"))
            .await;
        assert_eq!(page.console().len(), round);
    }
    for round in 1..=8 {
        page.eval(&format!(
            "work('image {round}', () => {{ new Image().src = '/{round}.png' }}); 0"
        ))
        .await;
        page.wait_for("the text", &format!("out.textContent === 'image {round}'"))
            .await;
        assert_eq!(page.violations().len(), round);
    }
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_console_has_what_an_input_caused() {
    let (_server, page, _) = open().await;
    page.eval(
        "window.fail = () => { const end = performance.now() + 20; \
             while (performance.now() < end); throw new Error('mine') }; \
         line.oninput = fail; \
         document.body.insertAdjacentHTML('beforeend', '<input id=\"file\" type=\"file\">'); \
         document.querySelector('#file').onchange = fail; line.focus(); 0",
    )
    .await;
    let file = std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml"));
    let mut missed = Vec::new();
    page.eval("line.onkeydown = fail; send.type = 'button'; send.onclick = fail; 0")
        .await;
    for round in 0..15 {
        for what in ["click", "press"] {
            let before = page.console().len();
            if what == "click" {
                page.click("#send").await;
            } else {
                page.eval("line.focus(); 0").await;
                page.press("ArrowLeft").await;
            }
            if page.console().len() == before {
                missed.push(format!("{what} {round}"));
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
        }
    }
    page.eval("line.onkeydown = null; line.focus(); 0").await;
    for round in 0..5 {
        for what in ["insert", "compose", "end", "files"] {
            let before = page.console().len();
            match what {
                "insert" => page.insert_text("a").await,
                "compose" => page.compose("b").await,
                "end" => page.insert_text("b").await,
                _ => {
                    page.eval("document.querySelector('#file').value = ''; 0")
                        .await;
                    page.set_files("#file", std::slice::from_ref(&file)).await;
                }
            }
            if page.console().len() == before {
                missed.push(format!("{what} {round}"));
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
        }
    }
    assert!(missed.is_empty(), "{missed:?}");
}

/// Statuses, and the names that Chromium gives them.
const STATUS: [(u16, &str); 8] = [
    (404, "Not Found"),
    (413, "Request Entity Too Large"),
    (414, "Request-URI Too Long"),
    (416, "Requested Range Not Satisfiable"),
    (418, "Invalid XPrivet Token"),
    (422, "Unprocessable Content"),
    (500, "Internal Server Error"),
    (510, "Not Extended (Obsoleted)"),
];

/// An answer of the test has no text for its status. The line has one.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_status_without_a_text_has_its_name_in_the_console() {
    let (_server, page, _) = open().await;
    for (status, name) in STATUS {
        let body = String::new();
        page.on_path("/answered", PostRule::Answer { status, body });
        let before = page.console().len();
        page.eval("fetch('/answered').then(answer => answer.text())")
            .await;
        let line = format!(
            "error: Failed to load resource: the server responded with a status of {status} ({name}) "
        );
        let console = page.console()[before..].join("|");
        assert!(console.starts_with(&line), "{console}");
        page.release_requests();
    }
}

/// The world of `eval` has a frame by its name, as the page has it.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_frame_has_its_name_without_javascript() {
    const PAGE: &str = "<!doctype html><link rel='icon' href='data:,'>\
        <iframe name='inner' srcdoc='<p>text</p>'></iframe><form name='ask'></form>";
    let server = TestServer::start(Router::new().route("/", get(async || Html(PAGE)))).await;
    let page = Page::open().await;
    page.disable_javascript().await;
    page.goto(&server.url("/")).await;
    for name in ["inner", "window.inner", "frames.inner"] {
        let text = format!("{name}.document.querySelector('p').textContent");
        assert_eq!(page.eval(&text).await, "text", "{name}");
    }
    page.expect(
        "the form",
        "window.ask === document.forms[0] && ask === document.forms[0]",
    )
    .await;
}

/// `exception` is only for what a script threw.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn an_error_of_the_browser_is_no_exception() {
    let (_server, page, _) = open().await;
    // The type of the file is wrong for a module.
    page.eval(
        "document.head.append(Object.assign(document.createElement('script'), \
         { type: 'module', src: '/there' })); 0",
    )
    .await;
    let console = console_of(&page, 1).await;
    assert!(console[0].starts_with("error: "), "{console:?}");
    page.eval(
        "setTimeout(() => { throw 'a text' }); setTimeout('var = 1'); \
         setTimeout(() => { throw new (class Own extends Error { name = 'Own' })('mine') }); 0",
    )
    .await;
    let console = console_of(&page, 4).await;
    assert!(
        console[1..]
            .iter()
            .all(|line| line.starts_with("exception: ")),
        "{console:?}"
    );
}

/// The page can write a text that is no Unicode. The line is not lost without
/// a word.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_console_line_that_cannot_be_read_is_not_silent() {
    let (_server, page, _) = open().await;
    page.eval("console.log('half \\ud800'); 0").await;
    let console = console_of(&page, 1).await;
    assert!(
        console[0].starts_with("error: ") && console[0].contains("cannot be read"),
        "{console:?}"
    );
}

/// Each directive, also those without `-src`, and a frame that never loads.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn each_directive_has_the_same_form() {
    const POLICY: &str = "default-src 'self'; script-src 'unsafe-inline'; img-src 'none'; \
        frame-src 'self' http://127.0.0.1:1; form-action 'none'; base-uri 'none'; \
        trusted-types one; require-trusted-types-for 'script'; object-src 'none'";
    let page_of = |policy: &'static str, body: &'static str| {
        get(async move || ([(header::CONTENT_SECURITY_POLICY, policy)], Html(body)))
    };
    let router = Router::new()
        .route(
            "/",
            page_of(
                POLICY,
                "<!doctype html><title>Policy</title><base href='http://a.test/b#c'>\
                 <form id='form' method='post' action='/save'></form>\
                 <img src='data:image/png,x'>\
                 <script>\
                 try { document.createElement('p').innerHTML = 'x' } catch {}\
                 try { trustedTypes.createPolicy('two', {}) } catch {}\
                 document.getElementById('form').submit()</script>",
            ),
        )
        .route(
            "/frames",
            page_of(
                "default-src 'self'; frame-src http://127.0.0.1:1",
                "<!doctype html><title>Frames</title><link rel='icon' href='/icon'>\
                 <iframe src='/blocked'></iframe>",
            ),
        )
        .route(
            "/outer",
            get(async || {
                Html(
                    "<!doctype html><title>Outer</title><link rel='icon' href='data:,'>\
                     <iframe src='/alone'></iframe>",
                )
            }),
        )
        .route("/alone", page_of("frame-ancestors 'none'", "alone"));
    let server = TestServer::start(router).await;
    let page = Page::open().await;
    page.goto(&server.url("/")).await;
    let form = format!("form-action blocked {}", server.url("/save"));
    let wanted = [
        "base-uri blocked http://a.test/b",
        &form,
        "img-src blocked data",
        "require-trusted-types-for blocked inline content",
        "trusted-types blocked inline content",
    ];
    let wait = async |count: usize| {
        let end = tokio::time::Instant::now() + Duration::from_secs(10);
        loop {
            let mut violations = page.violations();
            violations.sort();
            // Chromium also reports the icon that every page has.
            violations.dedup();
            if violations.len() >= count || tokio::time::Instant::now() > end {
                return violations;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    assert_eq!(wait(5).await, wanted);

    // The rule must not hold a request that does not exist.
    page.on_path("/blocked", PostRule::Hold);
    page.goto(&server.url("/frames")).await;
    let frame = format!("frame-src blocked {}", server.url("/blocked"));
    assert!(wait(6).await.contains(&frame), "{:?}", page.violations());
    tokio::time::sleep(Duration::from_millis(300)).await;
    let requests = page.requests();
    assert!(
        requests.iter().all(|sent| !sent.url.ends_with("/blocked")),
        "{requests:?}"
    );
    page.goto(&server.url("/outer")).await;
    let outer = format!("frame-ancestors blocked {}", server.url("/"));
    assert!(wait(7).await.contains(&outer), "{:?}", page.violations());
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_violation_has_one_form_in_each_browser() {
    let router = Router::new().route(
        "/",
        get(async || {
            (
                [(header::CONTENT_SECURITY_POLICY, "default-src 'none'")],
                Html(
                    "<!doctype html><p style='color: red'>text</p><script>1</script>\
                     <img src='/image.png'>",
                ),
            )
        }),
    );
    let server = TestServer::start(router).await;
    let page = Page::open().await;
    page.goto(&server.url("/")).await;
    let image = format!("img-src blocked {}", server.url("/image.png"));
    let wanted = [
        &image,
        "script-src-elem blocked inline content",
        "style-src-attr blocked inline content",
    ];
    let end = tokio::time::Instant::now() + Duration::from_secs(10);
    while page.violations().len() < 3 && tokio::time::Instant::now() < end {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let mut violations = page.violations();
    violations.sort();
    assert_eq!(violations, wanted);
    assert!(
        page.console()
            .iter()
            .any(|line| line.starts_with("error: ")),
        "{:?}",
        page.console()
    );
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_page_without_javascript_can_still_be_used() {
    let (server, page, bodies) = open().await;
    page.disable_javascript().await;
    page.goto(&server.url("/")).await;
    page.expect(
        "no script ran",
        "document.querySelector('#out').textContent === 'none'",
    )
    .await;
    page.type_into("#line", "old").await;
    page.type_into("#line", "a text").await;
    page.click("#send").await;
    page.wait_for("the answer", "document.body?.textContent === 'saved'")
        .await;
    assert_eq!(*bodies.lock().unwrap(), ["line=a+text"]);
    assert_eq!(page.posts()[0].kind, "Document");
}

/// The test uses the page as before: promises, the elements with an `id`, and
/// the values on `window`.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn an_expression_works_without_javascript() {
    let (server, page, _) = open().await;
    page.eval("window.before = { list: [1] }; 0").await;
    page.disable_javascript().await;
    assert_eq!(page.eval("[before, window.before.list[0]]").await, {
        json!([{ "list": [1] }, 1])
    });
    page.goto(&server.url("/")).await;
    let status = "fetch('/there').then(answer => answer.status)";
    assert_eq!(page.eval(status).await, 200);
    assert_eq!(page.eval("out.textContent").await, "none");
    page.eval("window.kept = 1; var also = 2; 0").await;
    assert_eq!(
        page.eval("[kept, also, typeof before]").await,
        json!([1, 2, "undefined"])
    );
    let problem = tokio::spawn(async move { page.eval("missing.value").await });
    let problem = problem.await.unwrap_err().into_panic();
    let problem = problem.downcast::<String>().unwrap();
    assert!(problem.contains("missing is not defined"), "{problem}");
}

/// An element that an expression names is the same one that the page gives.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn an_element_without_javascript_is_the_same_by_each_name() {
    let (server, page, _) = open().await;
    page.eval("window.kept = send; window.list = [send]; window.part = { send }; 0")
        .await;
    page.disable_javascript().await;
    let same = "[kept, list[0], part.send, window.kept, window.send, send]\
                .map(one => one === document.querySelector('#send'))";
    assert_eq!(page.eval(same).await, json!(vec![true; 6]));
    page.goto(&server.url("/")).await;
    // The first expression has no value, and gives none.
    assert_eq!(page.eval("var first = 1").await, json!(null));
    assert_eq!(page.eval("var second = 1").await, json!(null));
    let answers = page
        .eval(
            "line.focus(); [document.activeElement === line, window.line === line, \
             line instanceof HTMLInputElement, out.parentNode === document.body, \
             [...document.querySelectorAll('input')].indexOf(line), first]",
        )
        .await;
    assert_eq!(answers, json!([true, true, true, true, 0, 1]));
}

const EVENTS: &str = "window.events = []; \
    for (const kind of ['compositionstart', 'compositionupdate', 'compositionend', 'input']) \
        document.addEventListener(kind, event => { \
            events.push([kind, event.isTrusted, event.data ?? ''].join(' ')); }); 0";

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_composition_is_open_until_a_text_ends_it() {
    let (_server, page, _) = open().await;
    page.type_into("#line", "a").await;
    page.eval(EVENTS).await;
    let value = "document.querySelector('#line').value";
    page.compose("ㄋ").await;
    assert_eq!(page.eval(value).await, "aㄋ");
    page.compose("ㄋㄧˇ").await;
    assert_eq!(page.eval(value).await, "aㄋㄧˇ");
    page.expect("it is open", "!events.join().includes('compositionend')")
        .await;
    page.insert_text("你好").await;
    assert_eq!(page.eval(value).await, "a你好");
    let events = page.eval("events").await;
    let count = |name: &str| {
        let all = events.as_array().unwrap().iter();
        all.filter(|event| event.as_str().unwrap().starts_with(name))
            .count()
    };
    assert_eq!(
        (count("compositionstart"), count("compositionend")),
        (1, 1),
        "{events}"
    );
    // Chromium does not mark the end as trusted.
    let firefox = std::env::var("WEAVE_BROWSER").is_ok_and(|browser| browser == "firefox");
    page.expect(
        "a trusted start and updates, and an end with the text",
        &format!(
            "events.includes('compositionstart true ') \
             && events.includes('compositionupdate true ㄋ') \
             && events.includes('compositionupdate true ㄋㄧˇ') \
             && events.includes('compositionend {firefox} 你好')"
        ),
    )
    .await;
    // The next text is an ordinary one, and a second composition works.
    page.insert_text("!").await;
    page.compose("ㄏ").await;
    page.insert_text("好").await;
    assert_eq!(page.eval(value).await, "a你好!好");
}

/// An input method can also take its text back.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn an_empty_composition_is_the_end_of_it() {
    let (_server, page, _) = open().await;
    page.type_into("#line", "a").await;
    page.eval(EVENTS).await;
    page.compose("").await;
    assert_eq!(page.eval("events").await, json!([]), "nothing was open");
    page.compose("ㄋ").await;
    page.compose("").await;
    let value = "document.querySelector('#line').value";
    assert_eq!(page.eval(value).await, "a");
    page.expect(
        "the end",
        "events.filter(event => event.startsWith('compositionend')).length === 1",
    )
    .await;
    page.eval("events.length = 0").await;
    page.insert_text("b").await;
    assert_eq!(page.eval(value).await, "ab");
    page.expect(
        "an ordinary text",
        "!events.some(event => event.startsWith('composition'))",
    )
    .await;
}

/// An input method can say the same text twice, and the page can leave while a
/// composition is open.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_composition_can_repeat_and_does_not_outlive_its_page() {
    let (server, page, _) = open().await;
    let value = "document.querySelector('#line').value";
    page.click("#line").await;
    page.compose("ㄋ").await;
    page.compose("ㄋ").await;
    assert_eq!(page.eval(value).await, "ㄋ");
    page.goto(&server.url("/")).await;
    page.click("#line").await;
    page.compose("ㄋ").await;
    page.insert_text("你").await;
    assert_eq!(page.eval(value).await, "你");
    // The page can also leave by itself.
    page.compose("ㄏ").await;
    page.eval("window.old = 1; location.href = '/?next'; 0")
        .await;
    page.wait_for(
        "the next page",
        "!window.old && document.readyState === 'complete'",
    )
    .await;
    page.click("#line").await;
    page.insert_text("a").await;
    page.compose("ㄏ").await;
    page.insert_text("好").await;
    assert_eq!(page.eval(value).await, "a好");
    // The keys of the next page are not those of the old composition.
    page.compose("ㄏ").await;
    page.goto(&server.url("/")).await;
    page.click("#line").await;
    page.press("b").await;
    assert_eq!(page.eval(value).await, "b");
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_text_goes_to_the_field_in_a_frame() {
    let router = Router::new()
        .route(
            "/",
            get(async || {
                Html(
                    "<!doctype html><link rel='icon' href='data:,'><p>Frame</p>\
                     <iframe src='/field'></iframe>",
                )
            }),
        )
        .route(
            "/field",
            get(async || Html("<!doctype html><input id='in'>")),
        );
    let server = TestServer::start(router).await;
    let page = Page::open().await;
    page.goto(&server.url("/")).await;
    let field = "document.querySelector('iframe').contentDocument.querySelector('#in')";
    page.wait_for("the field", field).await;
    page.eval(&format!("{field}.focus(); 0")).await;
    page.insert_text("a").await;
    page.compose("ㄋ").await;
    page.insert_text("你").await;
    assert_eq!(page.eval(&format!("{field}.value")).await, "a你");
}

/// A field of another site, for example the one of a payment. Its frame can have
/// a process of its own.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_text_goes_to_the_field_in_a_frame_of_another_site() {
    const FIELD: &str = "<!doctype html><meta charset='utf-8'><link rel='icon' href='data:,'>\
        <input id='in' style='position: fixed; inset: 0; width: 100%; height: 100%'><script>\
        document.querySelector('#in').oninput = event => \
            parent.postMessage(event.target.value, '*')</script>";
    let router = Router::new()
        .route(
            "/",
            get(async || {
                Html(
                    "<!doctype html><meta charset='utf-8'><link rel='icon' href='data:,'>\
                     <script>onmessage = event => window.got = event.data</script><p>Frame</p>",
                )
            }),
        )
        .route("/field", get(async || Html(FIELD)));
    let server = TestServer::start(router).await;
    let page = Page::open().await;
    page.goto(&server.url("/")).await;
    let field = server.url("/field").replace("127.0.0.1", "localhost");
    page.eval(&format!(
        "new Promise(done => {{ const frame = document.createElement('iframe'); \
             frame.id = 'frame'; frame.onload = () => done(0); frame.src = '{field}'; \
             document.body.append(frame) }})"
    ))
    .await;
    page.click("#frame").await;
    page.insert_text("a").await;
    page.wait_for("the text", "window.got === 'a'").await;
    page.compose("ㄋ").await;
    page.wait_for("the composition", "window.got === 'aㄋ'")
        .await;
    page.insert_text("你").await;
    page.wait_for("the end of it", "window.got === 'a你'").await;
    page.press("b").await;
    page.wait_for("the key", "window.got === 'a你b'").await;
}

/// In Firefox the menu of a `<select>` is a part of the window. It must not take
/// the clicks after it, also when the page has a frame of another site.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn an_open_select_does_not_take_the_next_clicks() {
    const PAGE: &str = "<!doctype html><meta charset='utf-8'><link rel='icon' href='data:,'>\
        <p><select id='choice'><option>a<option>b</select> <button id='button'>Button</button>\
        <script>window.clicks = 0; button.onclick = () => clicks++; window.got = 0; \
        onmessage = () => got++</script>";
    const FRAME: &str = "<!doctype html><meta charset='utf-8'><link rel='icon' href='data:,'>\
        <p>Frame</p><script>onclick = () => parent.postMessage(0, '*')</script>";
    let router = Router::new()
        .route("/", get(async || Html(PAGE)))
        .route("/frame", get(async || Html(FRAME)));
    let server = TestServer::start(router).await;
    let page = Page::open().await;
    let source = server.url("/frame").replace("127.0.0.1", "localhost");
    for frame in [false, true] {
        page.goto(&server.url("/")).await;
        if frame {
            page.eval(&format!(
                "new Promise(done => {{ const frame = document.createElement('iframe'); \
                     frame.id = 'frame'; frame.onload = () => done(0); frame.src = '{source}'; \
                     document.body.append(frame) }})"
            ))
            .await;
        }
        for round in 1..=3 {
            page.click("#choice").await;
            // A key can open the menu again.
            if round == 2 {
                page.press("ArrowDown").await;
                page.press("Enter").await;
            }
            if frame {
                page.click("#frame").await;
                page.wait_for("the click in the frame", &format!("got === {round}"))
                    .await;
                page.click("#choice").await;
            }
            page.click("#button").await;
            assert_eq!(page.eval("clicks").await, round, "frame: {frame}");
        }
    }
}

/// The browser finds the target: the point in the frame is not the one in the
/// page.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_click_finds_its_place_in_a_frame_of_another_site() {
    const FIELD: &str = "<!doctype html><meta charset='utf-8'><link rel='icon' href='data:,'>\
        <body style='margin: 0'><input id='in' style='position: fixed; inset: 0; \
        width: 100%; height: 100%'><script>\
        onmousedown = event => parent.postMessage([event.clientX, event.clientY].join(), '*'); \
        onkeydown = event => parent.postMessage(event.key, '*')</script>";
    const PAGE: &str = "<!doctype html><meta charset='utf-8'><link rel='icon' href='data:,'>\
        <body style='margin: 0'><script>window.got = []; onmessage = event => got.push(event.data); \
        onmousedown = () => got.push('page')</script><p>Frame</p>";
    let router = Router::new()
        .route("/", get(async || Html(PAGE)))
        .route("/field", get(async || Html(FIELD)));
    let server = TestServer::start(router).await;
    let page = Page::open().await;
    let firefox = std::env::var("WEAVE_BROWSER").is_ok_and(|browser| browser == "firefox");
    let field = server.url("/field").replace("127.0.0.1", "localhost");
    // The place of a click in the frame, or `page` when it is not in it.
    for (name, tag, style, shadow, place) in [
        (
            "plain",
            "iframe",
            "width: 200px; height: 100px; border: 0",
            "",
            "100,50",
        ),
        (
            "a border",
            "iframe",
            "width: 200px; height: 100px; border: 20px solid",
            "",
            "100,50",
        ),
        (
            "padding",
            "iframe",
            "width: 200px; height: 100px; border: 0; padding-top: 60px",
            "",
            "100,20",
        ),
        (
            "on the padding",
            "iframe",
            "width: 200px; height: 100px; border: 0; padding-top: 200px",
            "",
            "page",
        ),
        (
            "larger",
            "iframe",
            "width: 200px; height: 100px; border: 0; transform: scale(2); transform-origin: 0 0",
            "",
            "100,50",
        ),
        (
            "smaller",
            "iframe",
            "width: 400px; height: 200px; border: 0; transform: scale(0.5); transform-origin: 0 0",
            "",
            "200,100",
        ),
        (
            "a shadow root",
            "iframe",
            "width: 200px; height: 100px; border: 0",
            "open",
            "100,50",
        ),
        (
            "a closed one",
            "iframe",
            "width: 200px; height: 100px; border: 0",
            "closed",
            "100,50",
        ),
        (
            "an object",
            "object",
            "width: 200px; height: 100px",
            "",
            "100,50",
        ),
    ] {
        // The first click can reach the page around it, see ADR 0029.
        if tag == "object" && firefox {
            continue;
        }
        page.goto(&server.url("/")).await;
        let source = if tag == "object" { "data" } else { "src" };
        page.eval(&format!(
            "new Promise(done => {{ const box = document.createElement('div'); box.id = 'box'; \
                 box.style = 'position: fixed; left: 0; top: 0'; document.body.append(box); \
                 const frame = document.createElement('{tag}'); frame.style = '{style}; display: block'; \
                 frame.onload = () => {{ const size = frame.getBoundingClientRect(); \
                     box.style.width = size.width + 'px'; \
                     box.style.height = size.height + 'px'; done(0) }}; \
                 frame.{source} = '{field}'; \
                 ('{shadow}' ? box.attachShadow({{ mode: '{shadow}' }}) : box).append(frame); }})"
        ))
        .await;
        page.click("#box").await;
        page.wait_for(name, &format!("got.join(' ') === '{place}'"))
            .await;
        if place != "page" {
            page.press("b").await;
            page.wait_for(name, &format!("got.join(' ') === '{place} b'"))
                .await;
        }
    }
}

/// The frame can have a process of its own, and with it a queue of its own.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_console_has_what_a_busy_frame_does() {
    const FIELD: &str = "<!doctype html><meta charset='utf-8'><link rel='icon' href='data:,'>\
        <input id='in' style='position: fixed; inset: 0; width: 100%; height: 100%'><script>\
        document.querySelector('#in').onkeydown = event => { const end = performance.now() + 30; \
            while (performance.now() < end); \
            if (event.key === 'a') throw new Error('mine'); \
            Promise.reject(new Error('mine')) }</script>";
    const PAGE: &str = "<!doctype html><meta charset='utf-8'><link rel='icon' href='data:,'>\
        <p>Frame</p>";
    let router = Router::new()
        .route("/", get(async || Html(PAGE)))
        .route("/field", get(async || Html(FIELD)));
    let server = TestServer::start(router).await;
    let page = Page::open().await;
    let firefox = std::env::var("WEAVE_BROWSER").is_ok_and(|browser| browser == "firefox");
    // Chromium does not record a frame of another site, see ADR 0029.
    let hosts: &[&str] = if firefox {
        &["127.0.0.1", "localhost"]
    } else {
        &["127.0.0.1"]
    };
    for host in hosts {
        page.goto(&server.url("/")).await;
        let field = server.url("/field").replace("127.0.0.1", host);
        page.eval(&format!(
            "new Promise(done => {{ const frame = document.createElement('iframe'); \
                 frame.id = 'frame'; frame.onload = () => done(0); frame.src = '{field}'; \
                 document.body.append(frame) }})"
        ))
        .await;
        page.click("#frame").await;
        for round in 0..5 {
            for key in ["a", "b"] {
                // In Chromium a rejection can come a moment later.
                if key == "b" && !firefox {
                    continue;
                }
                let before = page.console().len();
                page.press(key).await;
                assert_eq!(page.console().len(), before + 1, "{host} {key} {round}");
            }
        }
    }
}

/// The next part of the page comes all the time, also while a handler works.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_console_has_what_a_page_does_that_still_streams() {
    async fn stream() -> impl IntoResponse {
        let start = format!(
            "<!doctype html><meta charset='utf-8'><link rel='icon' href='data:,'>\
             <script>window.work = last => new Promise(done => {{\
             const {{ port1, port2 }} = new MessageChannel();\
             port1.addEventListener('message', () => done(0));\
             port1.addEventListener('message', () => {{ const end = performance.now() + 50;\
             while (performance.now() < end); last(); }});\
             port1.start(); port2.postMessage(0); }})</script><p>part</p><!--{}-->",
            "x".repeat(4000)
        );
        let parts = futures_util::stream::unfold(Some(start), async |start| {
            tokio::time::sleep(Duration::from_millis(5)).await;
            let part = start.unwrap_or_else(|| "<i>.</i>".to_owned());
            Some((Ok::<_, std::io::Error>(part), None))
        });
        (
            [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
            Body::from_stream(parts),
        )
    }
    let router = Router::new()
        .route("/", get(async || Html("<!doctype html><p>Start</p>")))
        .route("/stream", get(stream));
    let server = TestServer::start(router).await;
    let page = Page::open().await;
    page.goto(&server.url("/")).await;
    page.eval("location.href = '/stream'; 0").await;
    page.wait_for(
        "the first part",
        "window.work && document.querySelector('p')",
    )
    .await;
    let firefox = std::env::var("WEAVE_BROWSER").is_ok_and(|browser| browser == "firefox");
    for round in 0..10 {
        let before = page.console().len();
        page.eval("work(() => { throw new Error('mine') })").await;
        assert_eq!(page.console().len(), before + 1, "exception {round}");
        // In Chromium it can come a moment later, see ADR 0029.
        if firefox {
            page.eval("work(() => { Promise.reject(new Error('mine')) })")
                .await;
            assert_eq!(page.console().len(), before + 2, "rejection {round}");
        }
    }
    page.expect("a page that streams", "document.readyState === 'loading'")
        .await;
}

/// A link can open another tab. The driver stays with its own.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn another_tab_does_not_take_the_input() {
    let (server, page, _) = open().await;
    page.eval(
        "const link = document.createElement('a'); link.href = '/there'; link.target = '_blank'; \
         link.id = 'link'; link.textContent = 'Open'; document.body.append(link); 0",
    )
    .await;
    page.click("#link").await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    page.click("#line").await;
    page.insert_text("a").await;
    assert_eq!(
        page.eval("document.querySelector('#line').value").await,
        "a"
    );
    page.disable_javascript().await;
    page.goto(&server.url("/")).await;
    assert_eq!(page.eval("out.textContent").await, "none");
}

/// Firefox has no command for the manifest. It must not say "no errors".
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_manifest_is_there_or_a_failure() {
    static ASKED: AtomicUsize = AtomicUsize::new(0);
    let firefox = std::env::var("WEAVE_BROWSER").is_ok_and(|browser| browser == "firefox");
    for method in ["app_manifest", "installability_errors"] {
        let (server, page, _) = open().await;
        let asked = tokio::spawn(async move {
            let _server = server;
            let answer = match method {
                "app_manifest" => page.app_manifest().await,
                _ => page.installability_errors().await,
            };
            ASKED.fetch_add(1, Ordering::Relaxed);
            answer
        })
        .await;
        match asked {
            Ok(answer) => assert!(!firefox && !answer.is_null(), "{method}: {answer}"),
            Err(problem) => {
                let problem = problem.into_panic().downcast::<String>().unwrap();
                assert!(firefox, "{problem}");
                assert_eq!(*problem, format!("the browser `firefox` has no `{method}`"));
            }
        }
    }
    assert_eq!(ASKED.load(Ordering::Relaxed), if firefox { 0 } else { 2 });
}
