//! Temporary: measures on the runner how often an answer that does not end
//! has no headers in the page. It always fails, to show the numbers.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::http::header;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use futures_util::StreamExt;
use weave_browser_test::Page;

use super::files::open;

fn answer(typed: bool) -> Response {
    let first = futures_util::stream::iter([Ok::<_, std::io::Error>(vec![1_u8; 1024])]);
    let body = Body::from_stream(first.chain(futures_util::stream::pending()));
    if typed {
        let head = [
            (header::CONTENT_TYPE, "application/pdf"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ];
        (head, body).into_response()
    } else {
        body.into_response()
    }
}

/// The time until the page has `count` answers, or `None` after 15 seconds.
async fn headers(page: &Page, count: usize) -> Option<u128> {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(15) {
        if page.eval("window.__answers").await == count {
            return Some(start.elapsed().as_millis());
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    None
}

#[tokio::test]
#[ignore = "needs Chromium"]
async fn stress() {
    let mut lines = Vec::new();
    for typed in [false, true] {
        for (pages, rounds) in [(12, 1), (1, 100)] {
            let (mut lost, mut slowest) = (Vec::new(), 0);
            for at in 0..pages {
                let came = Arc::new(AtomicUsize::new(0));
                let count = Arc::clone(&came);
                let route = get(async move || {
                    count.fetch_add(1, Ordering::SeqCst);
                    answer(typed)
                });
                let (_server, page) = open("", route).await;
                for round in 1..=rounds {
                    page.click("#download").await;
                    let Some(took) = headers(&page, round).await else {
                        let came = came.load(Ordering::SeqCst);
                        lost.push(format!("page {at} round {round} server got {came}"));
                        break;
                    };
                    slowest = slowest.max(took);
                    page.click("#cancel").await;
                    page.wait_for_cancelled(round).await;
                }
            }
            lines.push(format!(
                "typed={typed} pages={pages} rounds={rounds} slowest={slowest}ms lost={lost:?}"
            ));
        }
    }
    panic!("MEASURED\n{}", lines.join("\n"));
}
