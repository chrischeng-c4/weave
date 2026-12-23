//! The BiDi socket: commands and their answers.

use std::collections::HashMap;
use std::time::Duration;

use futures_util::{SinkExt as _, StreamExt as _};
use serde_json::{Value, json};
use tokio::net::TcpStream;
use tokio::sync::{mpsc, oneshot};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

type Stream = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// The reply, or why there is none.
type Answer = oneshot::Sender<Result<Value, String>>;

struct Command {
    method: &'static str,
    params: Value,
    answer: Answer,
}

/// One task reads and writes the socket, also while no command is waiting.
pub(super) struct Socket {
    commands: mpsc::UnboundedSender<Command>,
    /// How long a command can take.
    limit: Duration,
}

impl Socket {
    pub(super) async fn connect(address: &str, limit: Duration) -> Result<Self, String> {
        let (stream, _) = tokio::time::timeout(limit, tokio_tungstenite::connect_async(address))
            .await
            .map_err(|_| "the BiDi socket of Firefox: no answer".to_owned())?
            .map_err(|problem| format!("the BiDi socket of Firefox: {problem}"))?;
        let (commands, receiver) = mpsc::unbounded_channel();
        tokio::spawn(run(stream, receiver));
        Ok(Self { commands, limit })
    }

    /// Sends a command and waits for its result.
    pub(super) async fn call(&self, method: &'static str, params: Value) -> Result<Value, String> {
        let (answer, result) = oneshot::channel();
        // The task ends only when the browser is gone. Then `answer` is
        // dropped, and `result` says so.
        let _ = self.commands.send(Command {
            method,
            params,
            answer,
        });
        let mut reply = tokio::time::timeout(self.limit, result)
            .await
            .map_err(|_| format!("{method}: no answer from Firefox"))?
            .map_err(|_| format!("{method}: the BiDi socket closed"))?
            .map_err(|problem| format!("{method}: {problem}"))?;
        if reply["type"] == "success" {
            return Ok(reply["result"].take());
        }
        let text = |name: &str| reply[name].as_str().unwrap_or_default().to_owned();
        Err(format!("{method}: {}: {}", text("error"), text("message")))
    }
}

async fn run(mut stream: Stream, mut commands: mpsc::UnboundedReceiver<Command>) {
    // When the task ends, a caller that still waits learns it at once.
    let mut waiting: HashMap<u64, Answer> = HashMap::new();
    let mut id = 0;
    loop {
        tokio::select! {
            command = commands.recv() => {
                let Some(command) = command else { break };
                id += 1;
                waiting.insert(id, command.answer);
                let message =
                    json!({ "id": id, "method": command.method, "params": command.params });
                if stream.send(Message::text(message.to_string())).await.is_err() {
                    break;
                }
            }
            message = stream.next() => {
                let Some(Ok(message)) = message else { break };
                let Message::Text(text) = message else { continue };
                let reply = match serde_json::from_str::<Value>(&text) {
                    Ok(reply) => reply,
                    Err(problem) => {
                        // It can be the answer to any of them.
                        for (_, answer) in waiting.drain() {
                            let _ = answer.send(Err(format!(
                                "Firefox sent a message that cannot be read: {problem}"
                            )));
                        }
                        continue;
                    }
                };
                // An event has no id. A late answer has no caller any more.
                if let Some(answer) = reply["id"].as_u64().and_then(|id| waiting.remove(&id)) {
                    let _ = answer.send(Ok(reply));
                }
            }
        }
    }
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
