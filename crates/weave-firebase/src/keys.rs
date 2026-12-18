//! Public JWKS keys for Firebase verifiers, and the cache that holds them.

use std::sync::RwLock;
use std::time::{Duration, Instant};

use jsonwebtoken::jwk::{Jwk, JwkSet};
use reqwest::header::CACHE_CONTROL;
use tokio::sync::Mutex;

/// Where Google publishes the public keys of App Check.
const APP_CHECK_URL: &str = "https://firebaseappcheck.googleapis.com/v1/jwks";

/// How long an App Check key set is used before a new request. Firebase allows
/// 6 hours.
const APP_CHECK_FRESH: Duration = Duration::from_secs(6 * 60 * 60);

/// Where Google publishes the public keys of Firebase Auth ID tokens.
const FIREBASE_AUTH_URL: &str =
    "https://www.googleapis.com/service_accounts/v1/jwk/securetoken@system.gserviceaccount.com";

/// Default TTL for Firebase Auth public keys when no `Cache-Control` `max-age`
/// header is present.
const FIREBASE_AUTH_FRESH: Duration = Duration::from_secs(60 * 60);

/// Minimum and maximum bounds when honoring a `Cache-Control: max-age` header.
const MIN_CACHE_MAX_AGE: Duration = Duration::from_secs(300);
const MAX_CACHE_MAX_AGE: Duration = Duration::from_secs(21_600);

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
    /// How long the current key set stays fresh.
    fresh_for: Option<Duration>,
    /// When the last request started.
    tried: Option<Instant>,
}

/// The keys of one verifier.
pub(crate) struct Keys {
    /// The client for the requests. `None` for a fixed key set.
    client: Option<reqwest::Client>,
    /// The JWKS endpoint URL.
    url: &'static str,
    /// Default TTL when no `Cache-Control` `max-age` is returned.
    default_fresh: Duration,
    state: RwLock<State>,
    /// Held during a request, so one request runs at a time.
    fetching: Mutex<()>,
}

impl Keys {
    /// Keys of App Check from Google (6h TTL).
    pub(crate) fn remote() -> Self {
        Self::remote_url(APP_CHECK_URL, APP_CHECK_FRESH)
    }

    /// Keys of Firebase Auth from Google (1h default TTL, honoring
    /// `Cache-Control` `max-age` clamped to 300s..=21600s).
    pub(crate) fn remote_firebase_auth() -> Self {
        Self::remote_url(FIREBASE_AUTH_URL, FIREBASE_AUTH_FRESH)
    }

    /// Keys fetched from a remote JWKS endpoint with the given default TTL.
    pub(crate) fn remote_url(url: &'static str, fresh: Duration) -> Self {
        let client = reqwest::Client::builder()
            .timeout(TIMEOUT)
            .build()
            .unwrap_or_default();
        Self {
            client: Some(client),
            url,
            default_fresh: fresh,
            state: RwLock::default(),
            fetching: Mutex::default(),
        }
    }

    /// A fixed key set. It never uses the network.
    pub(crate) fn fixed(set: JwkSet) -> Self {
        Self {
            client: None,
            url: "",
            default_fresh: Duration::ZERO,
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
        match fetch(client, self.url).await {
            Ok((set, max_age)) => {
                let key = set.find(kid).cloned();
                if let Ok(mut state) = self.state.write() {
                    state.set = Some(set);
                    state.fetched = Some(Instant::now());
                    state.fresh_for = Some(max_age.unwrap_or(self.default_fresh));
                }
                key
            }
            Err(error) => {
                // An old key is better than no service. Without a key the
                // token is refused.
                eprintln!(
                    "weave-firebase: the keys from {} did not load: {error}",
                    self.url
                );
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
        let ttl = state.fresh_for.unwrap_or(self.default_fresh);
        let fresh = state.fetched.is_some_and(|at| at.elapsed() < ttl);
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

async fn fetch(
    client: &reqwest::Client,
    url: &str,
) -> Result<(JwkSet, Option<Duration>), reqwest::Error> {
    let response = client.get(url).send().await?.error_for_status()?;
    let max_age = response
        .headers()
        .get(CACHE_CONTROL)
        .and_then(|value| value.to_str().ok())
        .and_then(parse_cache_control_max_age);
    let set = response.json().await?;
    Ok((set, max_age))
}

/// Parses `max-age=<seconds>` from a `Cache-Control` header value, clamped to
/// [`MIN_CACHE_MAX_AGE`]..=[`MAX_CACHE_MAX_AGE`].
fn parse_cache_control_max_age(header: &str) -> Option<Duration> {
    for directive in header.split(',') {
        let trimmed = directive.trim();
        let Some((name, value)) = trimmed.split_once('=') else {
            continue;
        };
        if name.trim().eq_ignore_ascii_case("max-age")
            && let Ok(secs) = value.trim().parse::<u64>()
        {
            return Some(Duration::from_secs(secs).clamp(MIN_CACHE_MAX_AGE, MAX_CACHE_MAX_AGE));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_clamps_cache_control_max_age() {
        assert_eq!(
            parse_cache_control_max_age("public, max-age=3600, must-revalidate"),
            Some(Duration::from_secs(3600))
        );
        assert_eq!(
            parse_cache_control_max_age("MAX-AGE=10"),
            Some(MIN_CACHE_MAX_AGE)
        );
        assert_eq!(
            parse_cache_control_max_age("max-age=999999"),
            Some(MAX_CACHE_MAX_AGE)
        );
        assert_eq!(parse_cache_control_max_age("no-cache"), None);
        assert_eq!(parse_cache_control_max_age("max-age=abc"), None);
    }
}
