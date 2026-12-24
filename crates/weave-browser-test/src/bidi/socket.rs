//! The BiDi socket: commands, their answers and the events.
//!
//! One task reads and writes the socket. It keeps what the browser reports and
//! it decides about each request, also while no command is waiting.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use futures_util::{SinkExt as _, StreamExt as _};
use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot};
use tokio_tungstenite::tungstenite::Message;

use super::events::{self, Order};
use crate::record::Record;
use crate::web_socket::{Stream, connect};

/// The reply, or why there is none.
type Answer = oneshot::Sender<Result<Value, String>>;

struct Command {
    method: &'static str,
    params: Value,
    then: Then,
}

/// What happens with the answer to a command.
enum Then {
    /// A caller waits for it.
    Tell(Answer),
    /// It is the body of this paused request.
    GoOn(Value),
    /// Fail this request. These are the parameters of `network.failRequest`.
    Fail(Value),
    Nothing,
}

pub(super) struct Socket {
    commands: mpsc::UnboundedSender<Command>,
    record: Arc<Mutex<Record>>,
    /// How long a command can take.
    limit: Duration,
}

impl Socket {
    pub(super) async fn connect(address: &str, limit: Duration) -> Result<Self, String> {
        let stream = tokio::time::timeout(limit, connect(address))
            .await
            .map_err(|_| "the BiDi socket of Firefox: no answer".to_owned())?
            .map_err(|problem| format!("the BiDi socket of Firefox: {problem}"))?;
        let (commands, receiver) = mpsc::unbounded_channel();
        let record = Arc::new(Mutex::new(Record::default()));
        tokio::spawn(run(stream, receiver, Arc::clone(&record)));
        Ok(Self {
            commands,
            record,
            limit,
        })
    }

    pub(super) fn record(&self) -> MutexGuard<'_, Record> {
        self.record.lock().expect("the record is not poisoned")
    }

    /// Sends a command and does not wait for its answer.
    pub(super) fn send(&self, method: &'static str, params: Value) {
        let _ = self.commands.send(Command {
            method,
            params,
            then: Then::Nothing,
        });
    }

    /// Sends a command and waits for its answer, which can be an error of the
    /// command. An `Err` means that there is no answer.
    pub(super) async fn answer(
        &self,
        method: &'static str,
        params: Value,
    ) -> Result<Value, String> {
        let (answer, result) = oneshot::channel();
        // The task ends only when the browser is gone. Then `answer` is
        // dropped, and `result` says so.
        let _ = self.commands.send(Command {
            method,
            params,
            then: Then::Tell(answer),
        });
        tokio::time::timeout(self.limit, result)
            .await
            .map_err(|_| format!("{method}: no answer from Firefox"))?
            .map_err(|_| format!("{method}: the BiDi socket closed"))?
            .map_err(|problem| format!("{method}: {problem}"))
    }

    /// Sends a command and waits for its result.
    pub(super) async fn call(&self, method: &'static str, params: Value) -> Result<Value, String> {
        let mut reply = self.answer(method, params).await?;
        if reply["type"] == "success" {
            return Ok(reply["result"].take());
        }
        let text = |name: &str| reply[name].as_str().unwrap_or_default().to_owned();
        Err(format!("{method}: {}: {}", text("error"), text("message")))
    }
}

/// The start of each event. It tells an event that cannot be read from an
/// answer that cannot be read.
const EVENT: &str = r#"{"type":"event""#;

async fn run(
    mut stream: Stream,
    mut commands: mpsc::UnboundedReceiver<Command>,
    record: Arc<Mutex<Record>>,
) {
    // When the task ends, a caller that still waits learns it at once.
    let mut waiting: HashMap<u64, Then> = HashMap::new();
    let mut id = 0;
    loop {
        let commands = tokio::select! {
            command = commands.recv() => {
                let Some(command) = command else { break };
                vec![command]
            }
            message = stream.next() => {
                let Some(Ok(message)) = message else { break };
                let Message::Text(text) = message else { continue };
                receive(&text, &mut waiting, &record)
            }
        };
        for command in commands {
            id += 1;
            if !matches!(command.then, Then::Nothing) {
                waiting.insert(id, command.then);
            }
            let message = json!({ "id": id, "method": command.method, "params": command.params });
            if stream
                .send(Message::text(message.to_string()))
                .await
                .is_err()
            {
                return;
            }
        }
    }
}

/// Takes one message. The result is the commands that the message needs.
fn receive(text: &str, waiting: &mut HashMap<u64, Then>, record: &Mutex<Record>) -> Vec<Command> {
    let mut record = record.lock().expect("the record is not poisoned");
    let first = first_order(text, waiting, &mut record);
    let mut orders: Vec<Order> = first.into_iter().collect();
    orders.extend(std::iter::from_fn(|| events::next(&mut record)));
    let window = record.window.as_deref();
    let commands = orders.into_iter().map(|order| command(order, window));
    commands.collect()
}

fn command(order: Order, window: Option<&str>) -> Command {
    match order {
        // `network.failRequest` stops a page load in the same way as a person
        // does, and then the old page stays. So the window first gives the
        // request the error of a server that cannot be reached. The first error
        // counts.
        Order::Fail(params) => match window {
            Some(window) => {
                let id = params["request"].as_str().unwrap_or_default();
                let number = id.split('-').next().unwrap_or_default();
                let refuse = format!("weaveWatch.refuse({}); 0", Value::from(number));
                Command {
                    method: "script.evaluate",
                    params: json!({
                        "expression": refuse,
                        "target": { "context": window },
                        "awaitPromise": false,
                    }),
                    then: Then::Fail(params),
                }
            }
            None => Command {
                method: "network.failRequest",
                params,
                then: Then::Nothing,
            },
        },
        Order::Send(method, params) => Command {
            method,
            params,
            then: Then::Nothing,
        },
        Order::ReadBody(request) => Command {
            method: "network.getData",
            params: json!({ "dataType": "request", "request": request["request"]["request"] }),
            then: Then::GoOn(request),
        },
    }
}

/// The id of a paused request, from the text of an event that is no JSON.
fn paused_id(text: &str) -> Option<&str> {
    let is_paused = text.contains(r#""method":"network.beforeRequestSent""#)
        && text.contains(r#""isBlocked":true"#);
    let (_, id) = text.split_once(r#""request":""#).filter(|_| is_paused)?;
    id.split('"').next()
}

fn first_order(text: &str, waiting: &mut HashMap<u64, Then>, record: &mut Record) -> Option<Order> {
    match serde_json::from_str::<Value>(text) {
        Ok(message) if message["type"] == "event" => events::event(&message, record),
        // A late answer has no caller any more.
        Ok(mut reply) => match reply["id"].as_u64().and_then(|id| waiting.remove(&id))? {
            Then::Tell(answer) => {
                let _ = answer.send(Ok(reply));
                None
            }
            Then::GoOn(request) => events::body_was_read(&request, &reply["result"].take(), record),
            Then::Fail(params) => Some(Order::Send("network.failRequest", params)),
            Then::Nothing => None,
        },
        Err(problem) if text.starts_with(EVENT) => {
            record.console.push(format!(
                "error: Firefox sent an event that cannot be read: {problem}"
            ));
            // Nobody can decide about this request, and it must not wait
            // for ever.
            let id = paused_id(text)?;
            Some(Order::Send(
                "network.continueRequest",
                json!({ "request": id }),
            ))
        }
        Err(problem) => {
            let problem = format!("Firefox sent a message that cannot be read: {problem}");
            // The one that it answers, or else it can be any of them.
            let known = answered_id(text).and_then(|id| waiting.remove(&id));
            if let Some(then) = known {
                return match then {
                    Then::Tell(answer) => {
                        let _ = answer.send(Err(problem));
                        None
                    }
                    then => without_answer(then, record),
                };
            }
            let mut paused = None;
            for (id, then) in std::mem::take(waiting) {
                match then {
                    Then::Tell(answer) => {
                        let _ = answer.send(Err(problem.clone()));
                    }
                    then if paused.is_none() => paused = Some(then),
                    then => {
                        waiting.insert(id, then);
                    }
                }
            }
            paused.and_then(|then| without_answer(then, record))
        }
    }
}

/// Goes on with a request, when the answer about it cannot be read.
fn without_answer(then: Then, record: &mut Record) -> Option<Order> {
    match then {
        Then::GoOn(request) => events::body_was_read(&request, &Value::Null, record),
        Then::Fail(params) => Some(Order::Send("network.failRequest", params)),
        Then::Tell(_) | Then::Nothing => None,
    }
}

/// The id of the command, from the text of an answer that is no JSON.
fn answered_id(text: &str) -> Option<u64> {
    let rest = text.strip_prefix(r#"{"type":"success","id":"#)?;
    rest.split(',').next()?.parse().ok()
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use futures_util::{SinkExt as _, StreamExt as _};
    use serde_json::{Value, json};
    use tokio::net::{TcpListener, TcpStream};
    use tokio_tungstenite::WebSocketStream;
    use tokio_tungstenite::tungstenite::Message;

    use super::Socket;
    use crate::record::PostRule;

    type Peer = WebSocketStream<TcpStream>;

    /// A server that speaks as Firefox does, and what the test scripts for it.
    async fn mock<F>(script: impl FnOnce(Peer) -> F, limit: Duration) -> Socket
    where
        F: Future<Output = ()> + Send + 'static,
    {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("ws://{}/session", listener.local_addr().unwrap());
        let (socket, peer) = tokio::join!(Socket::connect(&address, limit), async {
            let (stream, _) = listener.accept().await.unwrap();
            tokio_tungstenite::accept_async(stream).await.unwrap()
        });
        tokio::spawn(script(peer));
        socket.unwrap()
    }

    async fn command(peer: &mut Peer) -> Value {
        let message = peer.next().await.unwrap().unwrap();
        serde_json::from_str(message.to_text().unwrap()).unwrap()
    }

    async fn say(peer: &mut Peer, message: Value) {
        peer.send(Message::text(message.to_string())).await.unwrap();
    }

    const LONG: Duration = Duration::from_secs(20);

    #[tokio::test]
    async fn answers_find_their_commands_in_any_order_and_events_do_not_disturb() {
        let socket = mock(
            async |mut peer| {
                let first = command(&mut peer).await;
                let second = command(&mut peer).await;
                assert_eq!(first["method"], "a.one");
                assert_eq!(first["params"], json!({ "x": 1 }));
                say(
                    &mut peer,
                    json!({ "type": "event", "method": "log.entryAdded", "params": {} }),
                )
                .await;
                for (to, result) in [(&second, "second"), (&first, "first")] {
                    say(
                        &mut peer,
                        json!({ "type": "success", "id": to["id"], "result": result }),
                    )
                    .await;
                }
                std::future::pending().await
            },
            LONG,
        )
        .await;
        let (first, second) = tokio::join!(
            socket.call("a.one", json!({ "x": 1 })),
            socket.call("a.two", json!({}))
        );
        assert_eq!(first, Ok(json!("first")));
        assert_eq!(second, Ok(json!("second")));
    }

    #[tokio::test]
    async fn an_error_names_the_command_and_the_problem() {
        let socket = mock(
            async |mut peer| {
                let id = command(&mut peer).await["id"].clone();
                say(&mut peer, json!({ "type": "error", "id": id, "error": "no such frame", "message": "it is gone", "stacktrace": "long" })).await;
                std::future::pending().await
            },
            LONG,
        )
        .await;
        assert_eq!(
            socket.call("browsingContext.reload", json!({})).await,
            Err("browsingContext.reload: no such frame: it is gone".to_owned())
        );
    }

    #[tokio::test]
    async fn a_command_ends_at_its_time_limit_and_a_late_answer_is_dropped() {
        let socket = mock(
            async |mut peer| {
                let late = command(&mut peer).await["id"].clone();
                let next = command(&mut peer).await["id"].clone();
                say(
                    &mut peer,
                    json!({ "type": "success", "id": late, "result": "late" }),
                )
                .await;
                say(
                    &mut peer,
                    json!({ "type": "success", "id": next, "result": "next" }),
                )
                .await;
                std::future::pending().await
            },
            Duration::from_millis(300),
        )
        .await;
        assert_eq!(
            socket.call("script.evaluate", json!({})).await,
            Err("script.evaluate: no answer from Firefox".to_owned())
        );
        assert_eq!(socket.call("a.next", json!({})).await, Ok(json!("next")));
    }

    #[tokio::test]
    async fn a_closed_socket_ends_the_waiting_command_and_the_later_ones() {
        let socket = mock(
            async |mut peer| {
                command(&mut peer).await;
                drop(peer);
            },
            LONG,
        )
        .await;
        for _ in 0..2 {
            assert_eq!(
                socket.call("a.b", json!({})).await,
                Err("a.b: the BiDi socket closed".to_owned())
            );
        }
    }

    /// The page can write anything to its console. The commands go on, and the
    /// record says that something is missing.
    #[tokio::test]
    async fn an_event_that_cannot_be_read_disturbs_no_command() {
        let socket = mock(
            async |mut peer| {
                let id = command(&mut peer).await["id"].clone();
                let event =
                    r#"{"type":"event","method":"log.entryAdded","params":{"text":"\ud800"}}"#;
                peer.send(Message::text(event)).await.unwrap();
                say(
                    &mut peer,
                    json!({ "type": "success", "id": id, "result": 1 }),
                )
                .await;
                std::future::pending().await
            },
            LONG,
        )
        .await;
        assert_eq!(socket.call("a.b", json!({})).await, Ok(json!(1)));
        let console = socket.record().console.clone();
        assert_eq!(console.len(), 1);
        assert!(
            console[0].starts_with("error: Firefox sent an event that cannot be read"),
            "{console:?}"
        );
    }

    /// It happens also while no command waits.
    #[tokio::test]
    async fn a_paused_request_goes_on_by_itself() {
        let (done, went_on) = tokio::sync::oneshot::channel();
        let socket = mock(
            async |mut peer| {
                say(&mut peer, json!({ "type": "event", "method": "network.beforeRequestSent", "params": {
                    "context": "tab", "isBlocked": true, "redirectCount": 0,
                    "request": { "request": "7", "method": "POST", "url": "http://a/", "bodySize": 3, "headers": [] },
                } })).await;
                let read = command(&mut peer).await;
                assert_eq!(read["method"], "network.getData");
                say(&mut peer, json!({ "type": "error", "id": read["id"], "error": "no such network data", "message": "" })).await;
                let next = command(&mut peer).await;
                done.send((next["method"].clone(), next["params"].clone())).unwrap();
                std::future::pending().await
            },
            LONG,
        )
        .await;
        assert_eq!(
            went_on.await,
            Ok((json!("network.continueRequest"), json!({ "request": "7" })))
        );
        assert_eq!(socket.record().requests.len(), 1);
    }

    fn paused(id: &str, method: &str, size: u32, destination: &str) -> Value {
        json!({ "type": "event", "method": "network.beforeRequestSent", "params": {
            "context": "tab", "isBlocked": true, "redirectCount": 0,
            "request": {
                "request": id, "method": method, "url": format!("http://a/{id}"),
                "destination": destination, "bodySize": size, "headers": [],
            },
        } })
    }

    fn body(asked: &Value, text: &str) -> Value {
        json!({ "type": "success", "id": asked["id"], "result": {
            "bytes": { "type": "string", "value": text },
        } })
    }

    /// The method and the request of a command.
    fn parts(command: &Value) -> (String, String) {
        let text = |value: &Value| value.as_str().unwrap().to_owned();
        (
            text(&command["method"]),
            text(&command["params"]["request"]),
        )
    }

    /// A request without a body waits for the one before it. Then each of them
    /// goes on, also when one between them is held.
    #[tokio::test]
    async fn requests_keep_their_order_while_a_body_is_read() {
        let (done, went_on) = tokio::sync::oneshot::channel();
        let (go, ready) = tokio::sync::oneshot::channel::<()>();
        let socket = mock(
            async |mut peer| {
                ready.await.unwrap();
                say(&mut peer, paused("1", "POST", 3, "")).await;
                say(&mut peer, paused("hold", "GET", 0, "")).await;
                say(&mut peer, paused("3", "POST", 3, "")).await;
                say(&mut peer, paused("4", "GET", 0, "")).await;
                let first = command(&mut peer).await;
                let third = command(&mut peer).await;
                let mut commands = vec![parts(&first), parts(&third)];
                // The later body comes first.
                say(&mut peer, body(&third, "three")).await;
                say(&mut peer, body(&first, "one")).await;
                for _ in 0..3 {
                    commands.push(parts(&command(&mut peer).await));
                }
                done.send(commands).unwrap();
                std::future::pending().await
            },
            LONG,
        )
        .await;
        let hold = ("/hold".to_owned(), PostRule::Hold);
        socket.record().paths.extend([hold]);
        go.send(()).unwrap();
        let commands = tokio::time::timeout(Duration::from_secs(5), went_on);
        let commands = commands.await.expect("each request goes on").unwrap();
        let wanted = [
            ("network.getData", "1"),
            ("network.getData", "3"),
            ("network.continueRequest", "1"),
            ("network.continueRequest", "3"),
            ("network.continueRequest", "4"),
        ];
        assert_eq!(
            commands,
            wanted.map(|(method, id)| (method.to_owned(), id.to_owned()))
        );
        let record = socket.record();
        let sent = record.requests.iter();
        let sent: Vec<_> = sent
            .map(|sent| (&*sent.url, sent.body.as_deref()))
            .collect();
        assert_eq!(
            sent,
            [
                ("http://a/1", Some("one")),
                ("http://a/hold", None),
                ("http://a/3", Some("three")),
                ("http://a/4", None),
            ]
        );
        assert_eq!(record.held, ["hold"]);
    }

    /// Firefox reports a frame that the policy blocked as paused, and its end
    /// at once.
    #[tokio::test]
    async fn a_blocked_frame_is_no_request() {
        let (done, went_on) = tokio::sync::oneshot::channel();
        let socket = mock(
            async |mut peer| {
                say(&mut peer, paused("1", "GET", 0, "iframe")).await;
                say(
                    &mut peer,
                    json!({ "type": "event", "method": "network.fetchError", "params": {
                        "context": "tab", "errorText": "NS_BINDING_ABORTED",
                        "request": { "request": "1", "url": "http://a/1" },
                    } }),
                )
                .await;
                say(&mut peer, paused("2", "GET", 0, "iframe")).await;
                for _ in 0..2 {
                    let asked = command(&mut peer).await;
                    say(
                        &mut peer,
                        json!({ "type": "error", "id": asked["id"], "error": "no such network data" }),
                    )
                    .await;
                }
                done.send(parts(&command(&mut peer).await)).unwrap();
                std::future::pending().await
            },
            LONG,
        )
        .await;
        let next = tokio::time::timeout(Duration::from_secs(5), went_on);
        let next = next.await.expect("the second frame goes on").unwrap();
        assert_eq!(next, ("network.continueRequest".to_owned(), "2".to_owned()));
        let record = socket.record();
        assert_eq!(record.requests.len(), 1, "{:?}", record.requests);
        assert_eq!(record.requests[0].url, "http://a/2");
        assert_eq!(record.console, Vec::<String>::new());
    }

    /// Without a command it would wait for ever, and the page with it.
    #[tokio::test]
    async fn a_paused_request_that_cannot_be_read_goes_on() {
        let (done, went_on) = tokio::sync::oneshot::channel();
        let socket = mock(
            async |mut peer| {
                let event = paused("7-a", "GET", 0, "").to_string();
                let event = event.replace("\"headers\":[]", "\"headers\":[\"\\ud800\"]");
                // The keys as Firefox orders them.
                let event = format!("{{\"type\":\"event\",{}", &event[1..]);
                peer.send(Message::text(event)).await.unwrap();
                done.send(parts(&command(&mut peer).await)).unwrap();
                std::future::pending().await
            },
            LONG,
        )
        .await;
        let next = tokio::time::timeout(Duration::from_secs(5), went_on);
        let next = next.await.expect("the request goes on").unwrap();
        assert_eq!(
            next,
            ("network.continueRequest".to_owned(), "7-a".to_owned())
        );
        let record = socket.record();
        assert_eq!(record.console.len(), 1, "the record says it");
        assert!(record.requests.is_empty());
    }

    /// Nobody can say which command it answers.
    #[tokio::test]
    async fn an_answer_that_cannot_be_read_ends_the_waiting_command() {
        let socket = mock(
            async |mut peer| {
                command(&mut peer).await;
                peer.send(Message::text("{ no json")).await.unwrap();
                std::future::pending().await
            },
            LONG,
        )
        .await;
        let problem = socket.call("a.b", json!({})).await.unwrap_err();
        assert!(
            problem.starts_with("a.b: Firefox sent a message that cannot be read"),
            "{problem}"
        );
    }

    /// Its id can be readable, and then the other commands still wait.
    #[tokio::test]
    async fn an_answer_that_cannot_be_read_ends_only_its_command() {
        let socket = mock(
            async |mut peer| {
                let first = command(&mut peer).await["id"].clone();
                let second = command(&mut peer).await["id"].clone();
                let broken = format!(r#"{{"type":"success","id":{second},"result":"\ud800"}}"#);
                peer.send(Message::text(broken)).await.unwrap();
                say(
                    &mut peer,
                    json!({ "type": "success", "id": first, "result": 1 }),
                )
                .await;
                std::future::pending().await
            },
            LONG,
        )
        .await;
        let (first, second) = tokio::join!(
            socket.call("a.one", json!({})),
            socket.call("a.two", json!({}))
        );
        assert_eq!(first, Ok(json!(1)));
        assert!(second.unwrap_err().contains("cannot be read"));
    }

    #[tokio::test]
    async fn a_connection_ends_at_the_time_limit_too() {
        let silent = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("ws://{}/session", silent.local_addr().unwrap());
        let problem = Socket::connect(&address, Duration::from_millis(100))
            .await
            .err()
            .unwrap();
        assert_eq!(problem, "the BiDi socket of Firefox: no answer");
    }

    #[tokio::test]
    async fn a_refused_connection_is_an_error() {
        let free = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("ws://{}/session", free.local_addr().unwrap());
        drop(free);
        let problem = Socket::connect(&address, LONG).await.err().unwrap();
        assert!(problem.contains("the BiDi socket of Firefox"), "{problem}");
    }
}
