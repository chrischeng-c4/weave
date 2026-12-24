//! What a method waits for before it returns, with browsers that answer in the
//! worst order. No browser is needed.

use std::time::Duration;

use futures_util::{SinkExt as _, StreamExt as _};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::time::Instant;
use tokio_tungstenite::tungstenite::Message;

use super::Page;
use crate::bidi::Bidi;
use crate::cdp::Cdp;
use crate::driver::Driver;

fn page(driver: Driver) -> Page {
    Page {
        driver,
        timeout: Duration::from_secs(1),
    }
}

/// What a page of Firefox does with the questions after a value or an input.
#[derive(Clone, Copy)]
enum Questions {
    /// The first one waited while a handler worked. The line of the handler
    /// comes after this many answers.
    Answers(usize),
    /// The page is gone.
    Fail,
    /// The page works for ever.
    Ignore,
    /// The browser stops.
    Close,
}

/// A page of Firefox. The questions begin after the first command `method`.
async fn firefox(method: &'static str, questions: Questions) -> Page {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("ws://{}/session", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut peer = tokio_tungstenite::accept_async(stream).await.unwrap();
        let mut asked = None;
        while let Some(Ok(message)) = peer.next().await {
            let Ok(command) = serde_json::from_str::<Value>(message.to_text().unwrap()) else {
                break;
            };
            let id = &command["id"];
            let done = json!({ "type": "success", "id": id, "result": {
                "type": "success", "result": { "type": "number", "value": 1 },
            } });
            let mut say = vec![done];
            if let Some(asked) = &mut asked {
                *asked += 1;
                match questions {
                    Questions::Answers(before) if *asked == before + 1 => say.insert(
                        0,
                        json!({ "type": "event", "method": "log.entryAdded", "params": {
                            "type": "javascript", "level": "error", "text": "Error: mine",
                        } }),
                    ),
                    Questions::Answers(_) => {}
                    Questions::Fail => {
                        say = vec![json!({
                            "type": "error", "id": id, "error": "unknown error",
                            "message": "AbortError: Actor 'MessageHandlerFrame' destroyed",
                        })];
                    }
                    Questions::Ignore => say.clear(),
                    Questions::Close => break,
                }
            } else if command["method"] == method {
                asked = Some(0);
            }
            for message in say {
                peer.send(Message::text(message.to_string())).await.unwrap();
            }
        }
    });
    page(Driver::Bidi(
        Bidi::at(&address, Duration::from_millis(1500)).await,
    ))
}

/// The text of the failure of a method.
async fn failure(work: impl Future<Output = ()> + Send + 'static) -> String {
    let problem = tokio::spawn(work).await.expect_err("it must not pass");
    *problem.into_panic().downcast().expect("a message")
}

/// An exception comes after one answer, a violation after two, and a promise that
/// fails after three. ADR 0029 has the measurement.
#[tokio::test]
async fn firefox_can_answer_before_the_line_of_a_busy_handler() {
    for answers in 0..=3 {
        let page = firefox("script.evaluate", Questions::Answers(answers)).await;
        assert_eq!(page.eval("1").await, 1);
        assert_eq!(page.console(), ["exception: Error: mine"], "eval {answers}");

        let page = firefox("input.performActions", Questions::Answers(answers)).await;
        page.press("Enter").await;
        assert_eq!(
            page.console(),
            ["exception: Error: mine"],
            "press {answers}"
        );
    }
}

/// The console can miss something then, so a test must not go on.
#[tokio::test]
async fn a_busy_firefox_that_gives_no_answer_is_a_failure() {
    let page = firefox("script.evaluate", Questions::Ignore).await;
    let problem = failure(async move {
        page.eval("1").await;
    })
    .await;
    assert!(problem.contains("no answer from Firefox"), "{problem}");
    assert!(problem.contains("can be incomplete"), "{problem}");

    let page = firefox("script.evaluate", Questions::Close).await;
    let problem = failure(async move {
        page.eval("1").await;
    })
    .await;
    assert!(problem.contains("the BiDi socket closed"), "{problem}");
}

/// A click can leave the page. That is no failure of the click.
#[tokio::test]
async fn a_page_of_firefox_that_is_gone_is_no_failure() {
    let page = firefox("script.evaluate", Questions::Fail).await;
    assert_eq!(page.eval("1").await, 1);
    assert_eq!(page.console(), Vec::<String>::new());
}

/// The messages of Chromium, each one after a time.
type Script = Vec<(Duration, Value)>;

/// A page of Chromium. `question` is what it says to each question after the
/// first command `method`.
fn chromium(method: &'static str, question: impl Fn() -> Script + Send + 'static) -> Page {
    let mut asked = false;
    let cdp = Cdp::scripted(move |command| {
        if asked {
            return question();
        }
        asked = command == method;
        vec![(
            Duration::ZERO,
            json!({ "result": { "result": { "value": 1 } } }),
        )]
    });
    cdp.record().main_frame = Some("tab".to_owned());
    page(Driver::Cdp(cdp))
}

fn exception() -> Value {
    json!({ "method": "Runtime.exceptionThrown", "params": { "exceptionDetails": {
        "text": "Uncaught", "exception": { "description": "Error: mine" },
    } } })
}

/// A request that the browser paused.
fn paused(frame: &str) -> Value {
    json!({ "method": "Fetch.requestPaused", "sessionId": "tab", "params": {
        "requestId": "1", "networkId": "7.1", "frameId": frame, "resourceType": "Document",
        "request": { "method": "GET", "url": "http://a/next", "headers": {} },
    } })
}

#[tokio::test(start_paused = true)]
async fn chromium_can_need_longer_than_a_second() {
    for method in ["Runtime.evaluate", "Input.insertText"] {
        let page = chromium(method, || {
            vec![
                (Duration::from_secs(3), exception()),
                (Duration::ZERO, json!({ "result": {} })),
            ]
        });
        if method == "Runtime.evaluate" {
            page.eval("1").await;
        } else {
            page.insert_text("a").await;
        }
        assert_eq!(
            page.console(),
            ["exception: Uncaught Error: mine"],
            "{method}"
        );
    }
}

#[tokio::test(start_paused = true)]
async fn a_busy_chromium_that_gives_no_answer_is_a_failure() {
    // The load of a frame is no reason: the page around it still answers.
    for first in [None, Some(paused("frame"))] {
        let page = chromium("Input.insertText", move || {
            first
                .clone()
                .map(|event| (Duration::ZERO, event))
                .into_iter()
                .collect()
        });
        let problem = failure(async move { page.insert_text("a").await }).await;
        assert!(problem.contains("no answer from Chromium"), "{problem}");
        assert!(problem.contains("can be incomplete"), "{problem}");
    }
}

/// Chromium gives no answer until the next page is there.
#[tokio::test(start_paused = true)]
async fn chromium_does_not_wait_for_the_next_page() {
    let page = chromium("Input.insertText", || vec![(Duration::ZERO, paused("tab"))]);
    let start = Instant::now();
    page.insert_text("a").await;
    assert_eq!(start.elapsed(), Duration::from_secs(1));
}

/// The load is over, so it is no reason any more.
#[tokio::test(start_paused = true)]
async fn a_load_that_is_over_is_no_reason_for_chromium() {
    let answer = json!({ "method": "Network.responseReceived", "params": {
        "requestId": "7.1", "type": "Document", "frameId": "tab", "response": { "status": 200 },
    } });
    let failed = json!({ "method": "Network.loadingFailed", "params": {
        "requestId": "7.1", "canceled": true,
    } });
    for end in [answer, failed] {
        let page = chromium("Input.insertText", move || {
            vec![
                (Duration::ZERO, paused("tab")),
                (Duration::ZERO, end.clone()),
            ]
        });
        let problem = failure(async move { page.insert_text("a").await }).await;
        assert!(problem.contains("no answer from Chromium"), "{problem}");
    }
}

/// A click can leave the page. That is no failure of the click.
#[tokio::test(start_paused = true)]
async fn a_page_of_chromium_that_is_gone_is_no_failure() {
    let page = chromium("Input.insertText", || {
        vec![(
            Duration::ZERO,
            json!({ "error": { "code": -32000, "message": "Inspected target navigated or closed" } }),
        )]
    });
    page.insert_text("a").await;
}
