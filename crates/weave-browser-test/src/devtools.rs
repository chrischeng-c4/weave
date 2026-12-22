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
use tokio::net::TcpStream;
use tokio::sync::{mpsc, oneshot};
use tokio_tungstenite::tungstenite::{Error, Message};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

/// A request that the page sent.
#[derive(Clone, Debug)]
pub struct Request {
    /// `GET`, `POST` and so on.
    pub method: String,
    /// The full URL.
    pub url: String,
    /// The body of a post.
    pub body: Option<String>,
    /// What asked for it: `Document` for a page load, `XHR` or `Fetch` for a
    /// script (Chromium reports `XHR` also for `fetch`), `Stylesheet` and so
    /// on.
    pub kind: String,
    headers: Value,
    /// The id of the request in the events of the `Network` domain.
    network_id: String,
}

/// The path of a URL such as `http://host/path?query#fragment`.
fn path_of(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let path = rest.find('/').map_or("/", |at| &rest[at..]);
    path.split(['?', '#']).next().unwrap_or(path)
}

impl Request {
    /// Whether it asks for this path, with any query.
    pub(crate) fn is_for(&self, path: &str) -> bool {
        path_of(&self.url) == path
    }

    /// The value of a header. The case of the name does not matter.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .as_object()?
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .and_then(|(_, value)| value.as_str())
    }
}

/// What the browser does with the next posts, or with the next requests to a
/// path.
#[derive(Clone, Debug, Default)]
pub enum PostRule {
    /// The request goes to the server.
    #[default]
    Send,
    /// The request waits until `Page::release_requests`.
    Hold,
    /// The request fails as if the server cannot be reached. Other requests,
    /// such as a GET that follows, still reach the server.
    Fail,
    /// The server does not get the request. The page gets this answer.
    Answer {
        /// The HTTP status.
        status: u16,
        /// An HTML body.
        body: String,
    },
}

/// How a request ended.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum End {
    Done,
    Failed,
    /// The page stopped it.
    Cancelled,
}

/// What the browser reported.
#[derive(Default)]
pub(crate) struct Record {
    pub(crate) requests: Vec<Request>,
    /// The requests that ended, by their network id.
    pub(crate) ended: HashMap<String, End>,
    pub(crate) console: Vec<String>,
    pub(crate) violations: Vec<String>,
    pub(crate) document_status: Option<u16>,
    pub(crate) rule: PostRule,
    /// The rules for the paths, for each method.
    pub(crate) paths: HashMap<String, PostRule>,
    pub(crate) held: Vec<String>,
}

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;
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
        let (socket, _) = tokio_tungstenite::connect_async(address)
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

    /// Sends a command and waits for its result.
    pub(crate) async fn call(
        &self,
        session: Option<&str>,
        method: &'static str,
        params: Value,
    ) -> Result<Value, String> {
        let (answer, result) = oneshot::channel();
        self.send(session, method, params, Some(answer));
        let mut reply = tokio::time::timeout(Duration::from_secs(20), result)
            .await
            .map_err(|_| format!("{method}: no answer from Chromium"))?
            .map_err(|_| format!("{method}: the DevTools socket closed"))?;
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

async fn run(
    mut socket: Socket,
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
    let value: Value = serde_json::from_str(text).ok()?;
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

async fn write(
    socket: &mut Socket,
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

impl Record {
    /// The requests that the page stopped, in the order in which it sent them.
    pub(crate) fn cancelled(&self) -> Vec<Request> {
        let sent = self.requests.iter().enumerate();
        sent.filter(|(at, request)| {
            !self.is_redirected(*at) && self.ended.get(&request.network_id) == Some(&End::Cancelled)
        })
        .map(|(_, request)| request.clone())
        .collect()
    }

    /// Whether the answer of this request was a redirect. The hops of a
    /// redirect have one network id, and its events are about the last one.
    fn is_redirected(&self, at: usize) -> bool {
        let id = &self.requests[at].network_id;
        let mut later = self.requests[at + 1..].iter();
        !id.is_empty() && later.any(|later| later.network_id == *id)
    }

    /// One line for each request: method, URL and how far it got. A request
    /// that still sends its answer, such as an event stream, is not finished.
    pub(crate) fn request_lines(&self) -> Vec<String> {
        self.requests
            .iter()
            .enumerate()
            .map(|(at, request)| {
                let state = match self.ended.get(&request.network_id) {
                    _ if self.is_redirected(at) => "redirected",
                    Some(End::Done) => "done",
                    Some(End::Failed) => "failed",
                    Some(End::Cancelled) => "cancelled",
                    None => "not finished",
                };
                format!("{} {} ({state})", request.method, request.url)
            })
            .collect()
    }
}

/// Records an event. The result is the command that the event needs.
fn event(value: &Value, record: &mut Record) -> Option<Command> {
    let params = &value["params"];
    match value["method"].as_str()? {
        "Fetch.requestPaused" => return decide(params, value["sessionId"].as_str()?, record),
        "Network.responseReceived" if params["type"] == "Document" => {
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
                    Value::Null => text(&arg["description"]),
                    other => other.to_string(),
                })
                .collect();
            record
                .console
                .push(format!("{}: {}", text(&params["type"]), line.join(" ")));
        }
        "Runtime.exceptionThrown" => {
            let details = &params["exceptionDetails"];
            record.console.push(format!(
                "exception: {} {}",
                text(&details["text"]),
                text(&details["exception"]["description"])
            ));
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
    let rule = match record.paths.get(path_of(&url)) {
        Some(rule) => rule.clone(),
        None if method == "POST" => record.rule.clone(),
        None => PostRule::Send,
    };
    record.requests.push(Request {
        method,
        url,
        body: request["postData"].as_str().map(str::to_owned),
        kind: text(&params["resourceType"]),
        headers: request["headers"].clone(),
        network_id: text(&params["networkId"]),
    });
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
