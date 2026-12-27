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
        basic: false,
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
    /// The same for a frame of another site. Its process has a queue of its own,
    /// so only questions to the frame count.
    AnswersOfFrame(usize),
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
        let mut said = false;
        while let Some(Ok(message)) = peer.next().await {
            let Ok(command) = serde_json::from_str::<Value>(message.to_text().unwrap()) else {
                break;
            };
            let id = &command["id"];
            let done = json!({ "type": "success", "id": id, "result": {
                "type": "success", "result": { "type": "number", "value": 1 },
            } });
            let mut say = vec![done];
            if command["method"] == "browsingContext.getTree" {
                say[0]["result"] = json!({ "contexts": [{
                    "context": "tab", "children": [{ "context": "frame", "children": [] }],
                }] });
            } else if let Some(asked) = &mut asked {
                let of_frame = command["params"]["target"]["context"] == "frame";
                *asked +=
                    usize::from(of_frame == matches!(questions, Questions::AnswersOfFrame(_)));
                match questions {
                    Questions::Answers(before) | Questions::AnswersOfFrame(before)
                        if *asked == before + 1 && !said =>
                    {
                        said = true;
                        say.insert(
                            0,
                            json!({ "type": "event", "method": "log.entryAdded", "params": {
                            "type": "javascript", "level": "error", "text": "Error: mine",
                        } }),
                        );
                    }
                    Questions::Answers(_) | Questions::AnswersOfFrame(_) => {}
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

#[tokio::test]
async fn a_frame_of_firefox_can_have_a_queue_of_its_own() {
    for answers in 0..=3 {
        let page = firefox("script.evaluate", Questions::AnswersOfFrame(answers)).await;
        assert_eq!(page.eval("1").await, 1);
        assert_eq!(page.console(), ["exception: Error: mine"], "{answers}");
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

/// The reader must see what the click waited for.
#[tokio::test(start_paused = true)]
async fn a_click_in_chromium_says_which_sign_did_not_come() {
    for (scripts, sign) in [(true, "requestAnimationFrame"), (false, "screenshot")] {
        let mut asked = false;
        let cdp = Cdp::scripted(move |method| {
            let silent = asked || method == "Page.captureScreenshot";
            // The next question is the one for the frames.
            asked |= method == "Page.createIsolatedWorld";
            if silent {
                return Vec::new();
            }
            let answer =
                json!({ "result": { "result": { "value": true }, "executionContextId": 1 } });
            vec![(Duration::ZERO, answer)]
        });
        let page = page(Driver::Cdp(cdp));
        if !scripts {
            page.disable_javascript().await;
        }
        let problem = failure(async move { page.click("#b").await }).await;
        assert!(problem.contains("waited for a drawn page"), "{problem}");
        assert!(problem.contains(sign), "{problem}");
        assert!(problem.contains("no answer from Chromium"), "{problem}");
    }
}

/// The commands of a click, and the failure when there is one. The page is not
/// drawn yet for the first `early` questions about it.
async fn click_in_firefox(early: usize) -> (Vec<String>, Option<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("ws://{}/session", listener.local_addr().unwrap());
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let commands = std::sync::Arc::clone(&seen);
    tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut peer = tokio_tungstenite::accept_async(stream).await.unwrap();
        let mut early = early;
        while let Some(Ok(message)) = peer.next().await {
            let Ok(command) = serde_json::from_str::<Value>(message.to_text().unwrap()) else {
                break;
            };
            let expression = command["params"]["expression"].as_str().unwrap_or_default();
            let mut value = json!({ "type": "boolean", "value": true });
            if expression.contains("globalThis.drawn") {
                commands.lock().unwrap().push("drawn".to_owned());
                if early > 0 {
                    early -= 1;
                    value = json!({ "type": "boolean", "value": false });
                }
            } else if expression.contains("getBoundingClientRect") {
                let one = json!({ "type": "number", "value": 1 });
                value = json!({ "type": "array", "value": [one, one] });
            } else if command["method"] == "input.performActions" {
                commands.lock().unwrap().push("click".to_owned());
            } else if expression.contains("getEntriesByType") {
                // A page without a text has no such entry.
                value = json!({ "type": "boolean", "value": false });
            }
            let done = json!({ "type": "success", "id": command["id"], "result": {
                "type": "success", "result": value,
            } });
            peer.send(Message::text(done.to_string())).await.unwrap();
        }
    });
    let mut page = page(Driver::Bidi(
        Bidi::at(&address, Duration::from_secs(5)).await,
    ));
    page.timeout = Duration::from_millis(500);
    let clicked = tokio::spawn(async move { page.click("#b").await }).await;
    let problem = clicked.err().map(|problem| {
        *problem
            .into_panic()
            .downcast::<String>()
            .expect("a message")
    });
    let commands = seen.lock().unwrap().clone();
    (commands, problem)
}

#[tokio::test]
async fn a_click_in_firefox_waits_for_a_drawn_page() {
    let (commands, problem) = click_in_firefox(0).await;
    assert_eq!(problem, None);
    assert_eq!(commands, ["drawn", "click"]);
}

#[tokio::test]
async fn a_click_in_firefox_asks_until_the_page_is_drawn() {
    let (commands, problem) = click_in_firefox(1).await;
    assert_eq!(problem, None);
    assert_eq!(commands, ["drawn", "drawn", "click"]);
}

/// A click could get lost then.
#[tokio::test]
async fn a_firefox_that_draws_nothing_is_a_failure() {
    let (commands, problem) = click_in_firefox(usize::MAX).await;
    let problem = problem.expect("a failure");
    assert!(problem.contains("a drawn page"), "{problem}");
    assert!(!commands.contains(&"click".to_owned()), "{commands:?}");
}
