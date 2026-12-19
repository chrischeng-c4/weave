//! `event_source`: server-sent events in an island (ADR 0019).

use serde::de::DeserializeOwned;
use weave_reactive::{ReadSignal, signal};

/// What the connection of an [`EventSource`] does now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceState {
    /// The browser opens the connection, or opens it again. This is also the
    /// state on the server.
    Connecting,
    /// Events arrive.
    Open,
    /// The connection is closed for good: by [`EventSource::close`], by the
    /// unmount, or because the server answered with an error status, with 204
    /// or with another content type. [`EventSource::reopen`] connects again.
    Closed,
}

/// One event of the server.
#[derive(Clone, Debug)]
pub struct SourceEvent {
    data: String,
    id: String,
}

impl SourceEvent {
    /// The text of the `data:` lines, joined by a line feed.
    pub fn data(&self) -> &str {
        &self.data
    }

    /// The last `id:` that the stream sent, or `""`. An event without an `id:`
    /// has the ID of an earlier event.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Reads the data as JSON.
    ///
    /// # Errors
    ///
    /// When the data is not JSON, or does not fit `T`.
    pub fn json<T: DeserializeOwned>(&self) -> Result<T, serde_json::Error> {
        serde_json::from_str(&self.data)
    }
}

/// A connection to an event stream. [`event_source`] makes it. A clone is the
/// same connection.
#[derive(Clone)]
pub struct EventSource {
    state: ReadSignal<SourceState>,
}

/// Opens an event stream in the browser. On the server it opens nothing.
pub fn event_source(path: &str) -> EventSource {
    let _ = path;
    let (state, _) = signal(SourceState::Connecting);
    EventSource { state }
}

impl EventSource {
    /// Calls `handler` for every event of this name. An event without a name
    /// is `message`.
    #[allow(clippy::must_use_candidate, clippy::return_self_not_must_use)]
    pub fn on(self, name: &str, handler: impl FnMut(SourceEvent) + 'static) -> Self {
        let _ = (name, handler);
        self
    }

    /// The state of the connection.
    pub fn state(&self) -> ReadSignal<SourceState> {
        self.state
    }

    /// Ends the connection. A second call does nothing.
    pub fn close(&self) {}

    /// Closes the connection, when there is one, and opens a new one. A new
    /// connection does not send `Last-Event-ID`.
    pub fn reopen(&self) {}
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::{SourceEvent, SourceState, event_source};

    #[test]
    fn the_server_opens_nothing_and_stays_connecting() {
        let feed = event_source("/events").on("message", |_| panic!("no event on the server"));
        let state = feed.state();
        assert_eq!(state.get_untracked(), SourceState::Connecting);
        feed.close();
        feed.close();
        assert_eq!(state.get_untracked(), SourceState::Connecting);
        feed.clone().reopen();
        assert_eq!(state.get_untracked(), SourceState::Connecting);
    }

    #[test]
    fn an_event_reads_its_data_as_json_and_does_not_panic() {
        let event = SourceEvent {
            data: "[1,2]".to_owned(),
            id: "7".to_owned(),
        };
        assert_eq!((event.data(), event.id()), ("[1,2]", "7"));
        assert_eq!(event.json::<Vec<u8>>().unwrap(), [1, 2]);
        assert!(event.json::<String>().is_err());
    }
}
