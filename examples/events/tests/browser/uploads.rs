//! The progress of an upload in a headless Chromium (ADR 0030, decisions 11 to
//! 17).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use axum::Router;
use axum::extract::Request;
use axum::http::{Method, StatusCode, header};
use axum::response::IntoResponse;
use axum::routing::{MethodRouter, any, get, post};
use events::islands::uploads::{Uploads, UploadsProps};
use futures_util::StreamExt;
use tokio::sync::{Notify, mpsc};
use weave::view;
use weave_browser_test::{Page, TestServer};

use super::files::{OnDisk, next};
use super::http::text_is;
use super::{clean, document, island_ready, pkg_dir};

/// More than the buffers of a connection hold.
const LARGE: u64 = 64 * 1024 * 1024;

/// The page with an island that sends to `/api/upload`, or to `url`.
async fn open(api: MethodRouter, url: Option<String>) -> (TestServer, Page) {
    let to = url.unwrap_or_else(|| "/api/upload".to_owned());
    let router = events::app()
        .package_dir(pkg_dir())
        .route("/uploads", move |_| {
            let to = to.clone();
            async move { document(view! { <Uploads path=to/> }) }
        })
        .into_router()
        .route("/api/upload", api)
        .route("/favicon.ico", get(async || StatusCode::NO_CONTENT));
    let server = TestServer::start(router).await;
    let page = Page::open().await;
    page.goto(&server.url("/uploads")).await;
    island_ready(&page, "uploads").await;
    (server, page)
}

async fn choose_large(page: &Page, folder: &str) -> OnDisk {
    let (folder, path) = OnDisk::new(folder, "large.bin");
    let file = std::fs::File::create(&path).unwrap();
    file.set_len(LARGE).unwrap();
    page.set_files("#choose", &[path]).await;
    folder
}

/// A route that reads the first bytes, and the rest after `read`. It says how
/// many bytes came, and answers after `answer`.
struct Slow {
    read: Arc<Notify>,
    answer: Arc<Notify>,
    came: mpsc::UnboundedReceiver<u64>,
}

impl Slow {
    fn new() -> (Self, MethodRouter) {
        let (sender, came) = mpsc::unbounded_channel();
        let (read, answer) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
        let (go, end) = (Arc::clone(&read), Arc::clone(&answer));
        let route = post(async move |request: Request| {
            let mut body = request.into_body().into_data_stream();
            let mut size = body.next().await.unwrap().unwrap().len() as u64;
            go.notified().await;
            while let Some(Ok(part)) = body.next().await {
                size += part.len() as u64;
            }
            sender.send(size).unwrap();
            end.notified().await;
            StatusCode::CREATED
        });
        (Self { read, answer, came }, route)
    }
}

/// Each progress that the page saw: the bytes that were sent and the total.
async fn seen(page: &Page) -> Vec<(u64, u64)> {
    let seen = page.eval("document.getElementById('seen').textContent");
    serde_json::from_str(seen.await.as_str().unwrap()).unwrap()
}

async fn is_half_way(page: &Page) {
    page.wait_for(
        "a value between the start and the end",
        "JSON.parse(document.getElementById('seen').textContent)\
         .some(([sent, total]) => sent > 0 && sent < total)",
    )
    .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_large_upload_shows_values_on_the_way_and_the_total_at_the_end() {
    let (mut slow, route) = Slow::new();
    let (_server, page) = open(route, None).await;
    let _folder = choose_large(&page, "progress").await;
    page.click("#upload").await;
    is_half_way(&page).await;
    // The server does not read, so the upload cannot end.
    for (sent, total) in seen(&page).await {
        assert!(sent < total, "{sent} of {total}");
    }
    slow.read.notify_one();
    let total = next(&mut slow.came).await;
    // The server has it all and does not answer yet.
    let state = format!("true Some(({total}, {total})) None None");
    text_is(&page, "state", &state).await;
    slow.answer.notify_one();
    text_is(&page, "state", "false None Some(201) None").await;
    let seen = seen(&page).await;
    assert!(seen.is_sorted(), "{seen:?}");
    assert!(seen.iter().all(|now| now.1 == total), "{seen:?}");
    assert_eq!(seen.last(), Some(&(total, total)));
    // The form has a name and a boundary too.
    assert!((LARGE + 1..LARGE + 1024).contains(&total), "{total}");
    clean(&page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_small_upload_ends_with_the_total_and_no_body_has_no_progress() {
    let (_server, page) = open(any(async || StatusCode::OK), None).await;
    page.click("#upload").await;
    text_is(&page, "state", "false None Some(200) None").await;
    let small = seen(&page).await;
    let (sent, total) = *small.last().expect("a value");
    assert_eq!(sent, total);
    page.click("#get").await;
    page.wait_for_requests("/api/upload", 2).await;
    text_is(&page, "state", "false None Some(200) None").await;
    text_is(&page, "seen", "[]").await;
    clean(&page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn an_upload_goes_on_after_the_end_of_its_scope_and_tells_nobody() {
    let (mut slow, route) = Slow::new();
    let (_server, page) = open(route, None).await;
    let _folder = choose_large(&page, "closed").await;
    page.click("#upload").await;
    is_half_way(&page).await;
    page.click("#close").await;
    let before = seen(&page).await;
    slow.read.notify_one();
    let total = next(&mut slow.came).await;
    assert!(total > LARGE, "the upload goes on: {total}");
    slow.answer.notify_one();
    page.wait_for(
        "the end of the request",
        "performance.getEntriesByType('resource')\
         .some(entry => entry.name.endsWith('/api/upload') && entry.responseEnd > 0)",
    )
    .await;
    assert_eq!(seen(&page).await, before);
    assert_eq!(page.cancelled().len(), 0);
    // A read of a signal of the scope would panic, and the console show it.
    clean(&page, &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_reader_of_the_progress_can_cancel_the_upload() {
    // The first upload never gets an answer, so only the cancel can end it. An
    // answer could come before the cancel when the upload is fast.
    let first = Arc::new(AtomicBool::new(true));
    let route = post(async move |request: Request| {
        let first = first.swap(false, Ordering::Relaxed);
        let mut body = request.into_body().into_data_stream();
        while let Some(Ok(_)) = body.next().await {}
        if first {
            std::future::pending::<()>().await;
        }
        StatusCode::CREATED
    });
    let (_server, page) = open(route, None).await;
    let _folder = choose_large(&page, "stopped").await;
    page.click("#stop").await;
    page.wait_for_cancelled(1).await;
    text_is(&page, "state", "false None None None").await;
    assert_eq!(seen(&page).await.len(), 1, "no report after the cancel");
    // The next one works.
    page.click("#upload").await;
    text_is(&page, "state", "false None Some(201) None").await;
    assert_eq!(page.cancelled().len(), 1);
    clean(&page, &[]).await;
}

/// Another origin. It says the method of each request, and `asked` answers the
/// question of the browser (a CORS preflight).
async fn other_origin(asked: StatusCode) -> (TestServer, mpsc::UnboundedReceiver<Method>) {
    let (sender, methods) = mpsc::unbounded_channel();
    let route = any(async move |method: Method, request: Request| {
        let status = match method {
            Method::OPTIONS => asked,
            _ => StatusCode::CREATED,
        };
        sender.send(method).unwrap();
        let mut body = request.into_body().into_data_stream();
        while let Some(Ok(_)) = body.next().await {}
        (status, [(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")]).into_response()
    });
    let server = TestServer::start(Router::new().route("/upload", route)).await;
    (server, methods)
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_progress_makes_the_browser_ask_another_origin_first() {
    let (other, mut methods) = other_origin(StatusCode::NO_CONTENT).await;
    let nothing = || any(async || StatusCode::NOT_FOUND);
    let (_server, page) = open(nothing(), Some(other.url("/upload"))).await;
    page.click("#send").await;
    text_is(&page, "state", "false None Some(201) None").await;
    assert_eq!(next(&mut methods).await, Method::POST);
    assert!(methods.try_recv().is_err(), "`send` does not ask");
    page.click("#upload").await;
    assert_eq!(next(&mut methods).await, Method::OPTIONS);
    assert_eq!(next(&mut methods).await, Method::POST);
    text_is(&page, "state", "false None Some(201) None").await;
    clean(&page, &[]).await;

    // A server that does not know the question.
    let (other, mut methods) = other_origin(StatusCode::METHOD_NOT_ALLOWED).await;
    let (_server, page) = open(nothing(), Some(other.url("/upload"))).await;
    page.click("#upload").await;
    text_is(
        &page,
        "state",
        "false None None Some(Failed(Network(\"the browser gives no reason\")))",
    )
    .await;
    assert_eq!(next(&mut methods).await, Method::OPTIONS);
    assert!(methods.try_recv().is_err(), "nothing is sent");
    text_is(&page, "seen", "[]").await;
}
