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
    url: String,
    state: RwLock<State>,
    /// Held during a request, so one request runs at a time.
    fetching: Mutex<()>,
}

impl Keys {
    /// Keys that come from Google.
    pub(crate) fn remote() -> Self {
        Self::remote_at(URL.to_owned())
    }

    /// Keys of Firebase Auth at another address. Not written yet.
    #[cfg(test)]
    fn firebase_auth_at(url: String) -> Self {
        Self::remote_at(url)
    }

    fn remote_at(url: String) -> Self {
        let client = reqwest::Client::builder()
            .timeout(TIMEOUT)
            .build()
            .unwrap_or_default();
        Self {
            client: Some(client),
            url,
            state: RwLock::default(),
            fetching: Mutex::default(),
        }
    }

    /// A fixed key set. It never uses the network.
    pub(crate) fn fixed(set: JwkSet) -> Self {
        Self {
            client: None,
            url: String::new(),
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
        match fetch(client, &self.url).await {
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

async fn fetch(client: &reqwest::Client, url: &str) -> Result<JwkSet, reqwest::Error> {
    client
        .get(url)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use axum::Router;
    use axum::http::StatusCode;
    use axum::routing::get;
    use tokio::net::TcpListener;

    use super::*;

    #[tokio::test]
    async fn remote_keys_fetch_cache_throttle_and_handle_errors() {
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_bg = Arc::clone(&hits);
        let jwks = r#"{"keys":[{"kty":"RSA","kid":"k1","n":"AQAB","e":"AQAB"}]}"#;
        let router = Router::new().route(
            "/jwks",
            get(move || {
                let n = hits_bg.fetch_add(1, Ordering::SeqCst);
                async move {
                    if n == 0 {
                        (StatusCode::OK, jwks)
                    } else {
                        (StatusCode::INTERNAL_SERVER_ERROR, "boom")
                    }
                }
            }),
        );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, router).await;
        });

        let keys = Keys::remote_at(format!("http://{addr}/jwks"));
        // A second reader waiting for the first request must reuse its result.
        let (first, second) = tokio::join!(keys.find("k1"), keys.find("k1"));
        let first = first.expect("the first lookup must return the fetched key");
        assert_eq!(first.common.key_id.as_deref(), Some("k1"));
        assert_eq!(
            second.as_ref(),
            Some(&first),
            "the waiting reader received a different key"
        );
        assert_eq!(hits.load(Ordering::SeqCst), 1);

        // Cache hit does not refetch.
        assert!(keys.find("k1").await.is_some());
        assert_eq!(hits.load(Ordering::SeqCst), 1);

        // Unknown kid within PAUSE window is throttled (no network hit).
        assert!(keys.find("unknown").await.is_none());
        assert_eq!(hits.load(Ordering::SeqCst), 1);

        // Expire both freshness and pause -> refetches, hits 500, and keeps stale k1.
        {
            let mut st = keys.state.write().unwrap();
            st.fetched = Some(Instant::now() - FRESH - Duration::from_secs(1));
            st.tried = Some(Instant::now() - PAUSE - Duration::from_secs(1));
        }
        assert!(keys.find("k1").await.is_some());
        assert_eq!(hits.load(Ordering::SeqCst), 2);

        server.abort();
    }

    #[test]
    fn a_poisoned_cache_cannot_authorize_or_start_a_refresh() {
        let keys = Keys::remote_at("http://127.0.0.1/unused".into());
        let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _writer = keys.state.write().unwrap();
            panic!("interrupted cache writer");
        }));
        assert!(failed.is_err());
        assert!(keys.state.is_poisoned());
        let (found, fresh) = keys.look("missing");
        assert!(found.is_none());
        assert!(!fresh);
        assert!(!keys.start_request());
    }

    #[tokio::test]
    async fn a_failed_cache_write_does_not_lose_the_current_fetch_or_authorize_later_calls() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let keys = Arc::new(Keys::remote_at(format!(
            "http://{}/jwks",
            listener.local_addr().unwrap()
        )));
        let pending = Arc::clone(&keys);
        let router = Router::new().route(
            "/jwks",
            get(move || {
                // The request is in flight. Interrupt a writer before the response arrives.
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    let _writer = pending.state.write().unwrap();
                    panic!("interrupted cache writer");
                }));
                async { r#"{"keys":[{"kty":"RSA","kid":"fresh","n":"AQAB","e":"AQAB"}]}"# }
            }),
        );
        let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let found = keys.find("fresh").await.expect("fresh response");
        assert_eq!(found.common.key_id.as_deref(), Some("fresh"));
        assert!(keys.state.is_poisoned());
        assert!(keys.find("fresh").await.is_none());
        server.abort();
    }

    #[tokio::test]
    async fn fixed_keys_do_not_start_a_refresh_on_a_miss_or_evict_a_known_key() {
        let set: JwkSet =
            serde_json::from_str(r#"{"keys":[{"kty":"RSA","kid":"fixed","n":"AQAB","e":"AQAB"}]}"#)
                .unwrap();
        let keys = Keys::fixed(set);
        assert!(keys.find("unknown").await.is_none());
        let found = keys.find("fixed").await.unwrap();
        assert_eq!(found.common.key_id.as_deref(), Some("fixed"));
        assert!(keys.find("unknown").await.is_none());
        let state = keys.state.read().unwrap();
        assert!(state.tried.is_none());
        assert!(state.fetched.is_none());
    }

    /// A key server on a local port. Request `n` (from 0) gets `answer(n)`.
    /// The result is the URL and the number of requests.
    async fn key_server(
        cache_control: &'static str,
        delay: Duration,
        answers: usize,
    ) -> (String, Arc<AtomicUsize>) {
        let hits = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&hits);
        let router = Router::new().route(
            "/jwks",
            get(move || {
                let n = count.fetch_add(1, Ordering::SeqCst);
                async move {
                    tokio::time::sleep(delay).await;
                    let status = if n < answers {
                        StatusCode::OK
                    } else {
                        StatusCode::SERVICE_UNAVAILABLE
                    };
                    let body = r#"{"keys":[{"kty":"RSA","kid":"k1","n":"AQAB","e":"AQAB"}]}"#;
                    (status, [("cache-control", cache_control)], body)
                }
            }),
        );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/jwks", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        (url, hits)
    }

    /// Makes the key set and the last request this old.
    fn age(keys: &Keys, seconds: u64) {
        let past = Instant::now() - Duration::from_secs(seconds);
        let mut state = keys.state.write().unwrap();
        state.fetched = Some(past);
        state.tried = Some(past);
    }

    #[tokio::test]
    async fn auth_keys_are_fresh_for_max_age_within_limits() {
        // The header, a time at which the keys are fresh, and one at which
        // they are old.
        for (header, fresh, old) in [
            ("public, max-age=600, must-revalidate", 590, 610),
            ("MAX-AGE=1", 290, 310),
            ("max-age=999999", 21_590, 21_610),
            ("no-cache", 3_590, 3_610),
            ("max-age=soon", 3_590, 3_610),
        ] {
            let (url, hits) = key_server(header, Duration::ZERO, usize::MAX).await;
            let keys = Keys::firebase_auth_at(url);
            assert!(keys.find("k1").await.is_some());
            age(&keys, fresh);
            assert!(keys.find("k1").await.is_some());
            assert_eq!(hits.load(Ordering::SeqCst), 1, "{header} at {fresh}");
            age(&keys, old);
            assert!(keys.find("k1").await.is_some());
            assert_eq!(hits.load(Ordering::SeqCst), 2, "{header} at {old}");
        }
    }

    #[tokio::test]
    async fn old_auth_keys_stay_usable_for_24_hours_and_no_longer() {
        let (url, _) = key_server("max-age=600", Duration::ZERO, 1).await;
        let keys = Keys::firebase_auth_at(url);
        assert!(keys.find("k1").await.is_some());
        age(&keys, 24 * 3600 - 60);
        assert!(keys.find("k1").await.is_some());
        age(&keys, 24 * 3600 + 60);
        assert!(keys.find("k1").await.is_none());
        // Also while no new request starts.
        assert!(keys.find("k1").await.is_none());
    }

    #[tokio::test]
    async fn app_check_keys_keep_their_times() {
        let (url, hits) = key_server("max-age=600", Duration::ZERO, 1).await;
        let keys = Keys::remote_at(url);
        assert!(keys.find("k1").await.is_some());
        age(&keys, 6 * 3600 - 60);
        assert!(keys.find("k1").await.is_some());
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        age(&keys, 30 * 24 * 3600);
        assert!(keys.find("k1").await.is_some());
    }

    #[tokio::test]
    async fn many_unknown_kids_make_one_request() {
        let (url, hits) = key_server("", Duration::from_millis(50), usize::MAX).await;
        let keys = Arc::new(Keys::firebase_auth_at(url));
        let tasks: Vec<_> = (0..100)
            .map(|n| {
                let keys = Arc::clone(&keys);
                tokio::spawn(async move { keys.find(&format!("unknown-{n}")).await })
            })
            .collect();
        for task in tasks {
            assert!(task.await.unwrap().is_none());
        }
        assert!(keys.find("unknown").await.is_none());
        assert_eq!(hits.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn no_key_server_means_no_key() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/jwks", listener.local_addr().unwrap());
        drop(listener);
        assert!(Keys::firebase_auth_at(url).find("k1").await.is_none());
    }

    #[tokio::test]
    async fn a_request_finishes_when_its_caller_goes_away() {
        let (url, hits) = key_server("", Duration::from_millis(300), usize::MAX).await;
        let keys = Keys::firebase_auth_at(url);
        let gone = tokio::time::timeout(Duration::from_millis(100), keys.find("k1")).await;
        assert!(gone.is_err());
        assert!(keys.find("k1").await.is_some());
        assert_eq!(hits.load(Ordering::SeqCst), 1);
    }
}
