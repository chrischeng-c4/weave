//! The public keys of App Check, and the cache that holds them.

use std::sync::RwLock;
use std::time::{Duration, Instant};

use jsonwebtoken::jwk::{Jwk, JwkSet};
use tokio::sync::Mutex;

/// Where Google publishes the public keys of App Check.
const URL: &str = "https://firebaseappcheck.googleapis.com/v1/jwks";

/// How long a key set is used before a new request. Firebase allows 6 hours.
const FRESH: Duration = Duration::from_secs(6 * 60 * 60);

/// The shortest time between two requests for the key set. An unknown `kid`
/// in a token cannot make this server send a request for each token.
const PAUSE: Duration = Duration::from_secs(60);

/// How long one request for the key set can take.
const TIMEOUT: Duration = Duration::from_secs(10);

/// The key set and the times of the requests.
#[derive(Default)]
struct State {
    set: Option<JwkSet>,
    /// When the key set came.
    fetched: Option<Instant>,
    /// When the last request started.
    tried: Option<Instant>,
}

/// The keys of one verifier.
pub(crate) struct Keys {
    /// The client for the requests. `None` for a fixed key set.
    client: Option<reqwest::Client>,
    state: RwLock<State>,
    /// Held during a request, so one request runs at a time.
    fetching: Mutex<()>,
}

impl Keys {
    /// Keys that come from Google.
    pub(crate) fn remote() -> Self {
        let client = reqwest::Client::builder()
            .timeout(TIMEOUT)
            .build()
            .unwrap_or_default();
        Self {
            client: Some(client),
            state: RwLock::default(),
            fetching: Mutex::default(),
        }
    }

    /// A fixed key set. It never uses the network.
    pub(crate) fn fixed(set: JwkSet) -> Self {
        Self {
            client: None,
            state: RwLock::new(State {
                set: Some(set),
                ..State::default()
            }),
            fetching: Mutex::default(),
        }
    }

    /// The key with this `kid`. `None` when no key matches or no key is
    /// known: the caller refuses the token.
    pub(crate) async fn find(&self, kid: &str) -> Option<Jwk> {
        let Some(client) = &self.client else {
            return self.look(kid).0;
        };
        let (found, fresh) = self.look(kid);
        if found.is_some() && fresh {
            return found;
        }
        // The key is not known, or the key set is old. Ask for the key set,
        // one request at a time.
        let _guard = self.fetching.lock().await;
        let (found, fresh) = self.look(kid);
        if (found.is_some() && fresh) || !self.start_request() {
            return found;
        }
        match fetch(client).await {
            Ok(set) => {
                let key = set.find(kid).cloned();
                if let Ok(mut state) = self.state.write() {
                    state.set = Some(set);
                    state.fetched = Some(Instant::now());
                }
                key
            }
            Err(error) => {
                // An old key is better than no service. Without a key the
                // token is refused.
                eprintln!("weave-firebase: the App Check keys did not load: {error}");
                found
            }
        }
    }

    /// The key with this `kid`, and whether the key set is fresh.
    fn look(&self, kid: &str) -> (Option<Jwk>, bool) {
        let Ok(state) = self.state.read() else {
            return (None, false);
        };
        let found = state.set.as_ref().and_then(|set| set.find(kid)).cloned();
        let fresh = state.fetched.is_some_and(|at| at.elapsed() < FRESH);
        (found, fresh)
    }

    /// Records the start of a request. `false` when the last request is too
    /// recent.
    fn start_request(&self) -> bool {
        let Ok(mut state) = self.state.write() else {
            return false;
        };
        if state.tried.is_some_and(|at| at.elapsed() < PAUSE) {
            return false;
        }
        state.tried = Some(Instant::now());
        true
    }
}

async fn fetch(client: &reqwest::Client) -> Result<JwkSet, reqwest::Error> {
    client
        .get(URL)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await
}
