//! The DevTools socket: commands, their answers and the events.
//!
//! One task reads and writes the socket. It keeps what the browser reports and
//! it decides about each request, also while no command is waiting.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use futures_util::{SinkExt as _, StreamExt as _};
use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot};
use tokio_tungstenite::tungstenite::{Error, Message};

use crate::record::{End, PostRule, Record, Request};
use crate::web_socket::{Stream, connect};

type Waiting = Arc<Mutex<HashMap<u64, oneshot::Sender<Value>>>>;

struct Command {
    method: &'static str,
    params: Value,
    session: Option<String>,
    answer: Option<oneshot::Sender<Value>>,
}

#[derive(Clone)]
pub(crate) struct DevTools {
    commands: mpsc::UnboundedSender<Command>,
    record: Arc<Mutex<Record>>,
}

impl DevTools {
    pub(crate) async fn connect(address: &str) -> Self {
        let socket = connect(address)
            .await
            .expect("the DevTools socket of Chromium");
        let (commands, receiver) = mpsc::unbounded_channel();
        let record = Arc::new(Mutex::new(Record::default()));
        tokio::spawn(run(socket, receiver, Arc::clone(&record)));
        Self { commands, record }
    }

    pub(crate) fn record(&self) -> MutexGuard<'_, Record> {
        self.record.lock().expect("the record is not poisoned")
    }

    /// Sends a command and waits for its answer, which can be an error of the
    /// command. An `Err` means that there is no answer.
    pub(crate) async fn answer(
        &self,
        session: Option<&str>,
        method: &'static str,
        params: Value,
    ) -> Result<Value, String> {
        let (answer, result) = oneshot::channel();
        self.send(session, method, params, Some(answer));
        tokio::time::timeout(Duration::from_secs(20), result)
            .await
            .map_err(|_| format!("{method}: no answer from Chromium"))?
            .map_err(|_| format!("{method}: the DevTools socket closed"))
    }

    /// Sends a command and waits for its result.
    pub(crate) async fn call(
        &self,
        session: Option<&str>,
        method: &'static str,
        params: Value,
    ) -> Result<Value, String> {
        let mut reply = self.answer(session, method, params).await?;
        match reply.get("error") {
            Some(error) => Err(format!("{method}: {error}")),
            None => Ok(reply["result"].take()),
        }
    }

    /// Sends a command. The result goes to `answer`, when there is one.
    pub(crate) fn send(
        &self,
        session: Option<&str>,
        method: &'static str,
        params: Value,
        answer: Option<oneshot::Sender<Value>>,
    ) {
        // The task ends only when the browser is gone. Then `answer` is
        // dropped, and the caller learns that the socket closed.
        let _ = self.commands.send(Command {
            method,
            params,
            session: session.map(str::to_owned),
            answer,
        });
    }
}

#[cfg(test)]
impl DevTools {
    /// A browser without a socket. `script` gives its messages for a command,
    /// each one after a time: events, and the answer. Without an answer the
    /// command waits.
    pub(crate) fn scripted(
        mut script: impl FnMut(&str) -> Vec<(Duration, Value)> + Send + 'static,
    ) -> Self {
        let (commands, mut receiver) = mpsc::unbounded_channel::<Command>();
        let record = Arc::<Mutex<Record>>::default();
        let seen = Arc::clone(&record);
        tokio::spawn(async move {
            let mut waiting = Vec::new();
            while let Some(mut command) = receiver.recv().await {
                for (after, message) in script(command.method) {
                    tokio::time::sleep(after).await;
                    if message["method"].is_string() {
                        event(&message, &mut seen.lock().expect("not poisoned"));
                    } else if let Some(answer) = command.answer.take() {
                        let _ = answer.send(message);
                    }
                }
                waiting.push(command);
            }
        });
        Self { commands, record }
    }
}

async fn run(
    mut socket: Stream,
    mut commands: mpsc::UnboundedReceiver<Command>,
    record: Arc<Mutex<Record>>,
) {
    let waiting = Waiting::default();
    let mut id = 0;
    loop {
        let command = tokio::select! {
            command = commands.recv() => {
                let Some(command) = command else { break };
                Some(command)
            }
            message = socket.next() => {
                let Some(Ok(message)) = message else { break };
                receive(&message, &waiting, &record)
            }
        };
        if let Some(command) = command {
            id += 1;
            if write(&mut socket, &waiting, id, command).await.is_err() {
                break;
            }
        }
    }
    // A caller that still waits must not wait for its time limit.
    waiting.lock().expect("not poisoned").clear();
}

/// Takes one message. The result is the command that the message needs.
fn receive(message: &Message, waiting: &Waiting, record: &Mutex<Record>) -> Option<Command> {
    let Message::Text(text) = message else {
        return None;
    };
    let value: Value = match serde_json::from_str(text) {
        Ok(value) => value,
        // For example a text of the console that is no Unicode.
        Err(problem) => {
            let problem = format!("Chromium sent a message that cannot be read: {problem}");
            let repaired = serde_json::from_str(&without_halves(text)).unwrap_or(Value::Null);
            // The body of a request can be no text. The request must not wait
            // for ever, and the rules are for it too.
            if repaired["method"] == "Fetch.requestPaused" {
                repaired
            } else if repaired["id"].is_u64() {
                json!({ "id": repaired["id"], "error": problem })
            } else {
                let mut record = record.lock().expect("the record is not poisoned");
                record.console.push(format!("error: {problem}"));
                return None;
            }
        }
    };
    if let Some(answered) = value["id"].as_u64() {
        if let Some(sender) = waiting.lock().expect("not poisoned").remove(&answered) {
            let _ = sender.send(value);
        }
        return None;
    }
    event(
        &value,
        &mut record.lock().expect("the record is not poisoned"),
    )
}

/// JSON in which each half of a surrogate pair that stands alone is U+FFFD.
/// Chromium writes such a half for a text that is no Unicode.
fn without_halves(json: &str) -> String {
    let unit = |at: usize| {
        let digits = json.get(at..at + 6)?.strip_prefix("\\u")?;
        u16::from_str_radix(digits, 16).ok()
    };
    let mut whole = String::with_capacity(json.len());
    let mut at = 0;
    while let Some(next) = json[at..].find('\\') {
        whole.push_str(&json[at..at + next]);
        at += next;
        let length = match (unit(at), unit(at + 6)) {
            (Some(0xD800..=0xDBFF), Some(0xDC00..=0xDFFF)) => 12,
            (Some(0xD800..=0xDFFF), _) => {
                whole.push('\u{FFFD}');
                at += 6;
                continue;
            }
            // The character after the backslash can be a backslash too.
            _ => 2,
        };
        let end = json.len().min(at + length);
        whole.push_str(&json[at..end]);
        at = end;
    }
    whole + &json[at..]
}

async fn write(
    socket: &mut Stream,
    waiting: &Waiting,
    id: u64,
    command: Command,
) -> Result<(), Error> {
    let mut message = json!({ "id": id, "method": command.method, "params": command.params });
    if let Some(session) = command.session {
        message["sessionId"] = session.into();
    }
    if let Some(answer) = command.answer {
        waiting.lock().expect("not poisoned").insert(id, answer);
    }
    socket.send(Message::text(message.to_string())).await
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

/// Whether an event is about the page itself, and not about a frame in it.
fn is_of_page(params: &Value, record: &Record) -> bool {
    params["frameId"].is_null() || params["frameId"].as_str() == record.main_frame.as_deref()
}

/// Records an event. The result is the command that the event needs.
fn event(value: &Value, record: &mut Record) -> Option<Command> {
    let params = &value["params"];
    // The answer to the load of the page, or its end without one.
    if matches!(
        value["method"].as_str(),
        Some("Network.responseReceived" | "Network.loadingFinished" | "Network.loadingFailed")
    ) && record.next_page.as_deref() == params["requestId"].as_str()
    {
        record.next_page = None;
    }
    match value["method"].as_str()? {
        "Fetch.requestPaused" => return decide(params, value["sessionId"].as_str()?, record),
        // A frame in the page has the same type, and a status of its own.
        "Network.responseReceived"
            if params["type"] == "Document" && is_of_page(params, record) =>
        {
            record.document_status = params["response"]["status"]
                .as_u64()
                .and_then(|status| u16::try_from(status).ok());
        }
        "Network.loadingFinished" => {
            record.ended.insert(text(&params["requestId"]), End::Done);
        }
        "Network.loadingFailed" => {
            let end = if params["canceled"] == true {
                End::Cancelled
            } else {
                End::Failed
            };
            record.ended.insert(text(&params["requestId"]), end);
        }
        "Runtime.consoleAPICalled" => {
            let line: Vec<String> = params["args"]
                .as_array()?
                .iter()
                .map(|arg| match &arg["value"] {
                    Value::String(value) => value.clone(),
                    // `null` and `undefined` have no description.
                    Value::Null => ["description", "subtype", "type"]
                        .iter()
                        .find_map(|name| arg[name].as_str())
                        .unwrap_or_default()
                        .to_owned(),
                    other => other.to_string(),
                })
                .collect();
            record
                .console
                .push(format!("{}: {}", text(&params["type"]), line.join(" ")));
        }
        "Runtime.exceptionThrown" => {
            let details = &params["exceptionDetails"];
            let thrown = &details["exception"];
            // Only an object has a description. A text is a value.
            let what = match (&thrown["description"], &thrown["value"]) {
                (Value::String(what), _) | (_, Value::String(what)) => what.clone(),
                (_, Value::Null) => String::new(),
                (_, value) => value.to_string(),
            };
            record
                .console
                .push(format!("exception: {} {what}", text(&details["text"])));
        }
        "Log.entryAdded" => {
            let entry = &params["entry"];
            record.console.push(format!(
                "{}: {} {}",
                text(&entry["level"]),
                text(&entry["text"]),
                text(&entry["url"])
            ));
        }
        // The browser reports a violation here also when JavaScript is off.
        "Audits.issueAdded" if params["issue"]["code"] == "ContentSecurityPolicyIssue" => {
            let details = &params["issue"]["details"]["contentSecurityPolicyIssueDetails"];
            record.violations.push(format!(
                "{} blocked {}",
                text(&details["violatedDirective"]),
                details["blockedURL"].as_str().unwrap_or("inline content")
            ));
        }
        _ => {}
    }
    None
}

/// Records a request that paused, and says what happens to it.
fn decide(params: &Value, session: &str, record: &mut Record) -> Option<Command> {
    let request = &params["request"];
    let id = text(&params["requestId"]);
    let method = text(&request["method"]);
    let url = text(&request["url"]);
    let rule = record.rule_for(&method, &url);
    let network_id = text(&params["networkId"]);
    let place = record.place_of(&network_id);
    if params["resourceType"] == "Document" && is_of_page(params, record) {
        record.next_page = Some(network_id.clone());
    }
    let request = Request {
        method,
        url,
        body: request["postData"].as_str().map(str::to_owned),
        kind: text(&params["resourceType"]),
        headers: request["headers"].clone(),
        network_id,
    };
    record.requests.insert(place, request);
    let (method, params) = match rule {
        PostRule::Send => ("Fetch.continueRequest", json!({ "requestId": id })),
        PostRule::Hold => {
            record.held.push(id);
            return None;
        }
        PostRule::Fail => (
            "Fetch.failRequest",
            json!({ "requestId": id, "errorReason": "ConnectionRefused" }),
        ),
        PostRule::Answer { status, body } => (
            "Fetch.fulfillRequest",
            json!({
                "requestId": id,
                "responseCode": status,
                "responseHeaders": [
                    { "name": "content-type", "value": "text/html; charset=utf-8" }
                ],
                "body": STANDARD.encode(body),
            }),
        ),
    };
    Some(Command {
        method,
        params,
        session: Some(session.to_owned()),
        answer: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_half_that_stands_alone_is_replaced() {
        for (json, whole) in [
            (r#""a\ud800b""#, "\"a\u{FFFD}b\""),
            (
                r#""\udc00\ud800\ud800\udc00""#,
                "\"\u{FFFD}\u{FFFD}\\ud800\\udc00\"",
            ),
            (r#""\\ud800 \u00e9 \n""#, r#""\\ud800 \u00e9 \n""#),
            (r#""\\\udfffé""#, "\"\\\\\u{FFFD}é\""),
        ] {
            assert_eq!(without_halves(json), whole);
            assert!(serde_json::from_str::<String>(whole).is_ok(), "{whole}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn an_unanswered_command_times_out_and_discards_its_late_reply() {
        let (commands, mut receiver) = mpsc::unbounded_channel();
        let tools = DevTools {
            commands,
            record: Arc::default(),
        };
        let start = tokio::time::Instant::now();
        let error = tools
            .call(Some("page"), "Runtime.evaluate", json!({}))
            .await
            .unwrap_err();
        assert_eq!(error, "Runtime.evaluate: no answer from Chromium");
        assert!(start.elapsed() >= Duration::from_secs(20));
        let late = receiver.try_recv().unwrap();
        assert_eq!(late.session.as_deref(), Some("page"));
        assert!(late.answer.unwrap().send(json!({"result": 1})).is_err());
        drop(receiver);
        let error = tools
            .call(None, "Page.enable", json!({}))
            .await
            .unwrap_err();
        assert_eq!(error, "Page.enable: the DevTools socket closed");
    }
}
