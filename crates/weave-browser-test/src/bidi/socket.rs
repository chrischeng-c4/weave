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

    #[tokio::test]
    async fn a_refused_connection_is_an_error() {
        let free = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("ws://{}/session", free.local_addr().unwrap());
        drop(free);
        let problem = Socket::connect(&address, LONG).await.err().unwrap();
        assert!(problem.contains("the BiDi socket of Firefox"), "{problem}");
    }
}
