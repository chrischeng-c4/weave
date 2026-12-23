//! What the browser reports: requests, the status, the console and the
//! violations. And what a test can do to a page: hold a request, turn its
//! scripts off, and write with an input method. `WEAVE_BROWSER` chooses the
//! browser.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::http::{StatusCode, header};
use axum::response::{Html, Redirect};
use axum::routing::{get, post};
use serde_json::json;
use weave_browser_test::{Page, PostRule, Request, TestServer};

const HTML: &str = r#"<!doctype html><title>Record</title><link rel="icon" href="data:,">
<link rel="stylesheet" href="/style.css">
<form method="post" action="/save"><input id="line" name="line"><button id="send">Send</button></form>
<p id="out">none</p>
<script src="/script.js"></script>"#;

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
        .route("/save", post(save.clone()).put(save))
        .route("/moved", get(async || Redirect::to("/there")))
        .route("/there", get(async || Html("<title>There</title>")))
        .route("/gone", get(async || (StatusCode::NOT_FOUND, Html("gone"))))
        .route("/never", get(async || std::future::pending::<()>().await));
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
    page.expect(
        "a trusted start, and an end with the text",
        "events.includes('compositionstart true ') \
         && events.some(event => /^compositionend (true|false) 你好$/.test(event))",
    )
    .await;
    // The next text is an ordinary one, and a second composition works.
    page.insert_text("!").await;
    page.compose("ㄏ").await;
    page.insert_text("好").await;
    assert_eq!(page.eval(value).await, "a你好!好");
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
