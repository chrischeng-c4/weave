//! Files over HTTP in a headless Chromium (ADR 0030).

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::Request;
use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::routing::{any, get, put};
use events::islands::files::{Files, FilesProps};
use futures_util::StreamExt;
use tokio::sync::{Notify, mpsc};
use weave::{Csp, Security, view};
use weave_browser_test::{Page, TestServer};

use super::firefox;
use super::http::{BOTH_WAYS, FAILED, broken, text_is};
use super::{clean, document, island_ready, pkg_dir};

/// The page with an island that asks `/api/file`, in an app below `base`.
async fn open(base: &str, api: axum::routing::MethodRouter, progress: bool) -> (TestServer, Page) {
    println!("send_with_progress: {progress}");
    let router = events::app()
        .base_path_nested(base)
        .package_dir(pkg_dir())
        .security(Security::new().csp(Csp::new()))
        .route("/files", move |_| async move {
            document(view! { <Files path="/api/file".to_owned() progress=progress/> })
        })
        .into_router()
        .merge(Router::new().route(&format!("{base}/api/file"), api))
        .route("/favicon.ico", get(async || StatusCode::NO_CONTENT));
    let server = TestServer::start(router).await;
    let page = Page::open().await;
    // Counts the answers of the API whose headers the page has. The start of
    // the island uses `fetch` too.
    page.run_before_load(
        "window.__answers = 0; const send = window.fetch; \
         window.fetch = async (...all) => { \
             const answer = await send(...all); \
             if (answer.url.endsWith('/api/file')) window.__answers += 1; \
             return answer; }; \
         const open = XMLHttpRequest.prototype.open; \
         XMLHttpRequest.prototype.open = function (...all) { \
             this.addEventListener('readystatechange', () => { \
                 if (this.readyState === 2) window.__answers += 1; }); \
             return open.apply(this, all); };",
    )
    .await;
    page.goto(&server.url(&format!("{base}/files"))).await;
    island_ready(&page, "files").await;
    (server, page)
}

/// A file on the disk, until the drop.
pub(super) struct OnDisk(PathBuf);

impl OnDisk {
    /// `folder` is a name that no other test uses.
    pub(super) fn new(folder: &str, name: &str) -> (Self, PathBuf) {
        let id = std::process::id();
        let folder = std::env::temp_dir().join(format!("weave-{folder}-{id}"));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join(name);
        (Self(folder), path)
    }
}

impl Drop for OnDisk {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

type Sent = (Method, HeaderMap, Bytes);

/// A route that gives the test what it got.
fn keep() -> (axum::routing::MethodRouter, mpsc::UnboundedReceiver<Sent>) {
    let (sender, receiver) = mpsc::unbounded_channel();
    let route = any(
        async move |method: Method, headers: HeaderMap, body: Bytes| {
            sender.send((method, headers, body)).unwrap();
            StatusCode::NO_CONTENT
        },
    );
    (route, receiver)
}

pub(super) async fn next<T>(receiver: &mut mpsc::UnboundedReceiver<T>) -> T {
    tokio::time::timeout(Duration::from_secs(20), receiver.recv())
        .await
        .expect("the server says something in time")
        .expect("the route is there")
}

/// The boundary that the browser wrote into the `content-type`.
fn boundary(headers: &HeaderMap) -> String {
    let kind = headers[header::CONTENT_TYPE].to_str().unwrap();
    let boundary = kind.strip_prefix("multipart/form-data; boundary=");
    boundary.unwrap_or_else(|| panic!("{kind}")).to_owned()
}

/// The body of a form with these parts: the header lines and the bytes.
fn form(boundary: &str, parts: &[(&str, &[u8])]) -> Vec<u8> {
    let mut body = Vec::new();
    for (head, bytes) in parts {
        body.extend(
            format!("--{boundary}\r\nContent-Disposition: form-data; {head}\r\n\r\n").bytes(),
        );
        body.extend(*bytes);
        body.extend(b"\r\n");
    }
    body.extend(format!("--{boundary}--\r\n").bytes());
    body
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_form_with_text_and_bytes_reaches_the_server_unchanged() {
    for progress in BOTH_WAYS {
        let (route, mut sent) = keep();
        // Only below the base path: a request without it finds nothing.
        let (_server, page) = open("/base", route, progress).await;
        page.click("#form").await;
        let (method, headers, body) = next(&mut sent).await;
        assert_eq!(method, Method::POST);
        assert_eq!(headers["x-app"], "yes");
        let all: Vec<u8> = (0..=255).collect();
        let wanted = form(
            &boundary(&headers),
            &[
                // A form of the browser has CRLF at the end of a line.
                (r#"name="note""#, "茶\r\nだ".as_bytes()),
                (
                    "name=\"photo\"; filename=\"tea.png\"\r\nContent-Type: image/png",
                    &all,
                ),
                (r#"name="note""#, b""),
                (
                    "name=\"photo\"; filename=\"a%22b.txt\"\r\nContent-Type: application/octet-stream",
                    b"x",
                ),
            ],
        );
        assert!(body == wanted, "{}", String::from_utf8_lossy(&body));
        text_is(&page, "value", "204 type=- disposition=- other=- []").await;
        clean(&page, &[]).await;
    }
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_file_that_the_user_chose_is_sent_with_put() {
    for progress in BOTH_WAYS {
        let (route, mut sent) = keep();
        let (_server, page) = open("", route, progress).await;
        let (_folder, path) = OnDisk::new("chosen", "report.csv");
        let bytes = b"a,b\n\xff\x00,2\n";
        std::fs::write(&path, bytes).unwrap();
        page.set_files("#choose", &[path]).await;
        page.click("#chosen").await;
        let (method, headers, body) = next(&mut sent).await;
        assert_eq!(method, Method::PUT);
        assert_eq!(headers["x-about"], "report.csv text/csv 9");
        let wanted = form(
            &boundary(&headers),
            &[(
                "name=\"photo\"; filename=\"report.csv\"\r\nContent-Type: text/csv",
                bytes,
            )],
        );
        assert!(body == wanted, "{}", String::from_utf8_lossy(&body));
        text_is(&page, "value", "204 type=- disposition=- other=- []").await;
        clean(&page, &[]).await;
    }
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn an_answer_gives_its_bytes_and_its_headers() {
    for progress in BOTH_WAYS {
        let all: Vec<u8> = (0..=255).collect();
        let body = all.clone();
        let route = get(async move || {
            (
                [
                    ("content-type", "application/pdf"),
                    ("content-disposition", "attachment; filename=\"tea.pdf\""),
                    ("x-other", "one"),
                ],
                body,
            )
        });
        let (_server, page) = open("", route, progress).await;
        page.click("#download").await;
        let wanted = format!(
            "200 type=application/pdf disposition=attachment; filename=\"tea.pdf\" other=one {all:?}"
        );
        text_is(&page, "value", &wanted).await;
        clean(&page, &[]).await;
    }
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_cancel_stops_an_upload_that_is_on_its_way() {
    for progress in BOTH_WAYS {
        let (sender, mut said) = mpsc::unbounded_channel::<Result<usize, usize>>();
        let go = Arc::new(Notify::new());
        let wait = Arc::clone(&go);
        // Reads the first bytes, waits for the test, and then reads the rest.
        let route = put(async move |request: Request| {
            let mut body = request.into_body().into_data_stream();
            let mut size = body.next().await.unwrap().unwrap().len();
            sender.send(Ok(size)).unwrap();
            wait.notified().await;
            while let Some(part) = body.next().await {
                let Ok(part) = part else {
                    sender.send(Err(size)).unwrap();
                    return;
                };
                size += part.len();
            }
            sender.send(Ok(size)).unwrap();
        });
        let (_server, page) = open("", route, progress).await;
        // More than the buffers of a connection hold.
        let large = 64 * 1024 * 1024;
        let (_folder, path) = OnDisk::new("large", "large.bin");
        let file = std::fs::File::create(&path).unwrap();
        file.set_len(large).unwrap();
        page.set_files("#choose", &[path]).await;
        page.click("#chosen").await;
        next(&mut said).await.expect("the upload starts");
        assert_eq!(page.cancelled().len(), 0);
        page.click("#cancel").await;
        page.wait_for_cancelled(1).await;
        assert_eq!(page.cancelled()[0].method, "PUT");
        go.notify_one();
        let end = next(&mut said).await;
        let size = end.expect_err("the connection ends before the body does");
        assert!((size as u64) < large, "{size}");
        text_is(&page, "running", "false").await;
        text_is(&page, "error", "None").await;
        text_is(&page, "value", "").await;
        clean(&page, &[]).await;
    }
}

/// Tells the test when the server drops the answer.
struct Gone(mpsc::UnboundedSender<()>);

impl Drop for Gone {
    fn drop(&mut self) {
        let _ = self.0.send(());
    }
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_cancel_stops_an_answer_whose_headers_came() {
    for progress in BOTH_WAYS {
        let (sender, mut gone) = mpsc::unbounded_channel();
        // The first bytes come, and the rest never does.
        let route = get(async move || {
            let gone = Gone(sender.clone());
            let first = futures_util::stream::iter([Ok::<_, std::io::Error>(vec![1_u8; 1024])]);
            let rest = futures_util::stream::poll_fn(move |_| {
                let _ = &gone;
                std::task::Poll::Pending
            });
            // With a type, the browser does not hold the answer back to guess one
            // from the first bytes.
            (
                [
                    (header::CONTENT_TYPE, "application/pdf"),
                    (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
                ],
                Body::from_stream(first.chain(rest)),
            )
        });
        let (_server, page) = open("", route, progress).await;
        page.expect("no answer before the click", "window.__answers === 0")
            .await;
        page.click("#download").await;
        page.wait_for("the headers of the answer", "window.__answers === 1")
            .await;
        text_is(&page, "running", "true").await;
        assert_eq!(page.cancelled().len(), 0);
        assert!(gone.try_recv().is_err(), "the answer is still on its way");
        page.click("#cancel").await;
        page.wait_for_cancelled(1).await;
        next(&mut gone).await;
        text_is(&page, "running", "false").await;
        text_is(&page, "error", "None").await;
        text_is(&page, "value", "").await;
        clean(&page, &[]).await;
    }
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn an_answer_that_breaks_in_its_body_is_a_network_error() {
    for progress in BOTH_WAYS {
        for status in [StatusCode::OK, StatusCode::BAD_GATEWAY] {
            let route = get(async move || (status, broken()));
            let (_server, page) = open("", route, progress).await;
            page.click("#download").await;
            // Firefox takes a cut-off body with a status of 400 or more as
            // complete, with and without a driver: the app gets the part.
            if firefox() && status == StatusCode::BAD_GATEWAY {
                page.wait_for(
                    "the status with the part of the body",
                    "document.getElementById('error').textContent.startsWith(\
                     'Some(Failed(Status { status: 502, body: \\\"[1\\\"')",
                )
                .await;
            } else {
                page.wait_for(
                    "a network error and no part of the answer",
                    "document.getElementById('error').textContent.startsWith('Some(Failed(Network(') \
                     && document.getElementById('value').textContent === ''",
                )
                .await;
            }
            clean(&page, &[FAILED]).await;
        }
    }
}
