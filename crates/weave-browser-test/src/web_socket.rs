//! The connection to a browser, for each protocol.

use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Error;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

pub(crate) type Stream = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// Connects without a limit for the size of a message. The browser is our own,
/// and it sends the body of a request as one message. With the usual limit of
/// 16 MiB a large upload would close the socket.
pub(crate) async fn connect(address: &str) -> Result<Stream, Error> {
    let config = WebSocketConfig::default()
        .max_message_size(None)
        .max_frame_size(None);
    let connected = tokio_tungstenite::connect_async_with_config(address, Some(config), false);
    connected.await.map(|(stream, _)| stream)
}
