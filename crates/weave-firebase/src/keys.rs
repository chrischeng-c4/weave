//! The public keys of App Check and of Firebase Auth, and their cache.

use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use jsonwebtoken::jwk::{Jwk, JwkSet};
use tokio::runtime::Handle;
use tokio::sync::watch;

/// Where Google publishes the public keys of App Check.
const APP_CHECK_URL: &str = "https://firebaseappcheck.googleapis.com/v1/jwks";

/// Where Google publishes the public keys of Firebase Auth ID tokens.
const AUTH_URL: &str =
    "https://www.googleapis.com/service_accounts/v1/jwk/securetoken@system.gserviceaccount.com";

/// How long an App Check key set is used before a new request. Firebase allows
/// 6 hours.
const FRESH: Duration = Duration::from_secs(6 * 60 * 60);

/// How long a Firebase Auth key set is fresh without a `max-age`.
const AUTH_FRESH: Duration = Duration::from_secs(60 * 60);

/// The limits of the `max-age` of a Firebase Auth key set.
const MIN_MAX_AGE: Duration = Duration::from_secs(5 * 60);
const MAX_MAX_AGE: Duration = FRESH;

/// How long after it came a key set can be used, when no new one can be had.
const LIMIT: Duration = Duration::from_secs(24 * 60 * 60);

/// The pause between two requests for the key set while a usable set is
/// known, and the longest pause without one. An unknown `kid` in a token cannot
/// make this server send a request for each token.
const PAUSE: Duration = Duration::from_secs(60);

/// The pause after the first failed request while no usable key set is known.
/// Each further failure doubles it, up to [`PAUSE`].
const FIRST_PAUSE: Duration = Duration::from_secs(1);

/// How long one request for the key set can take.
const TIMEOUT: Duration = Duration::from_secs(10);

/// How long after the start of a request a token with a known key waits for the
/// new set. After that the old key is used.
const GRACE: Duration = Duration::from_secs(2);

/// How long a token without a usable known key waits for a request: a little
/// more than [`TIMEOUT`]. It ends the wait when the task of the request makes
/// no progress.
const WAIT: Duration = Duration::from_secs(TIMEOUT.as_secs() + 1);

/// The largest answer of a key server that is read. The sets of Google have a
/// few kilobytes.
const MAX_ANSWER: usize = 64 * 1024;

/// The key set and the times of the requests.
#[derive(Default)]
struct State {
    set: Option<Arc<JwkSet>>,
    /// When the key set came.
    fetched: Option<Instant>,
    /// How long the key set is fresh. `None` for the time of the source.
    fresh_for: Option<Duration>,
    /// When the last request started or, after its end, ended.
    tried: Option<Instant>,
    /// The requests that failed with no usable key set, since the last one
    /// that succeeded.
    failures: u32,
    /// The last request, until it succeeds or fails.
    running: Option<Running>,
}

/// A request for the key set that has started.
#[derive(Clone)]
struct Running {
    started: Instant,
    /// Gets the new set. It closes without one when the request fails.
    answer: watch::Receiver<Option<Arc<JwkSet>>>,
}

/// Where a key set comes from, and the rules for its times.
struct Source {
    url: String,
    /// The name in the log.
    name: &'static str,
    /// How long a key set is fresh.
    fresh: Duration,
    /// Whether the `max-age` of the answer replaces `fresh`.
    uses_max_age: bool,
    /// How old a key set can be and still be used.
    limit: Duration,
}

/// The keys of one verifier.
pub(crate) struct Keys {
    /// The client for the requests. `None` for a fixed key set.
    client: Option<reqwest::Client>,
    source: Source,
    state: Arc<RwLock<State>>,
}

impl Keys {
    /// The keys of App Check from Google.
    pub(crate) fn remote() -> Self {
        Self::remote_at(APP_CHECK_URL.to_owned()).https_only()
    }

    /// The keys of Firebase Auth from Google.
    pub(crate) fn firebase_auth() -> Self {
        Self::firebase_auth_at(AUTH_URL.to_owned()).https_only()
    }

    /// Refuses plain HTTP. The addresses of Google use it; a local test server
    /// does not.
    fn https_only(mut self) -> Self {
        self.client = client(builder().https_only(true));
        self
    }

    fn remote_at(url: String) -> Self {
        Self::from_source(Source {
            url,
            name: "App Check",
            fresh: FRESH,
            uses_max_age: false,
            limit: LIMIT,
        })
    }

    fn firebase_auth_at(url: String) -> Self {
        Self::from_source(Source {
            url,
            name: "Firebase Auth",
            fresh: AUTH_FRESH,
            uses_max_age: true,
            limit: LIMIT,
        })
    }

    fn from_source(source: Source) -> Self {
        Self {
            client: client(builder()),
            source,
            state: Arc::default(),
        }
    }

    #[cfg(test)]
    pub(crate) fn url(&self) -> &str {
        &self.source.url
    }

    /// A fixed key set. It never uses the network.
    pub(crate) fn fixed(set: JwkSet) -> Self {
        Self {
            client: None,
            source: Source {
                url: String::new(),
                name: "fixed",
                fresh: Duration::MAX,
                uses_max_age: false,
                limit: Duration::MAX,
            },
            state: Arc::new(RwLock::new(State {
                set: Some(Arc::new(set)),
                ..State::default()
            })),
        }
    }

    /// The key with this `kid`. `None` when no key matches or no key is
    /// known: the caller refuses the token.
    ///
    /// A fresh known key is returned at once. Else the caller waits for a new
    /// set, and only that set counts. For a known key from an old set that is
    /// still usable, the wait ends 2 seconds after the start of the request, and
    /// the old key is returned. It is also returned when the request fails, and
    /// when no request can start yet.
    ///
    /// Without a known key, the wait ends after 11 seconds. Outside a tokio
    /// runtime nothing is requested or awaited.
    ///
    /// The request runs in a task of its own. On a platform that limits the CPU
    /// after a response, a request that takes more than 2 seconds can stay
    /// unfinished, and the old keys then stay in use, up to their limit.
    pub(crate) async fn find(&self, kid: &str) -> Option<Jwk> {
        let Some(client) = &self.client else {
            return self.look(kid).0;
        };
        let (found, fresh) = self.look(kid);
        if found.is_some() && fresh {
            return found;
        }
        self.refresh(client, kid, found).await
    }

    /// The part of [`Keys::find`] after its first look found `found`: waits for
    /// a new set.
    async fn refresh(
        &self,
        client: &reqwest::Client,
        kid: &str,
        found: Option<Jwk>,
    ) -> Option<Jwk> {
        // No request: look again, because one can have just ended.
        let Some(mut running) = self.join_or_start(client) else {
            return self.look(kid).0;
        };
        let answer = running.answer.wait_for(Option::is_some);
        let wait = if found.is_some() {
            GRACE.saturating_sub(running.started.elapsed())
        } else {
            WAIT
        };
        match tokio::time::timeout(wait, answer).await.ok() {
            Some(Ok(set)) => set.as_ref().and_then(|set| set.find(kid)).cloned(),
            // The request failed or takes too long.
            _ => self.look(kid).0,
        }
    }

    /// The request that runs, or a new one. `None` when the last request is too
    /// recent, and outside a tokio runtime. Both happen under one lock, so no
    /// caller can miss a request that another one starts.
    ///
    /// The request is a task of its own: it finishes also when its callers go
    /// away.
    fn join_or_start(&self, client: &reqwest::Client) -> Option<Running> {
        // Before the lock: a panic under it would poison the cache.
        let runtime = Handle::try_current().ok()?;
        let mut state = self.state.write().ok()?;
        // A closed channel is left by a task that did not end normally.
        if let Some(running) = &state.running
            && running.answer.has_changed().is_ok()
        {
            return Some(running.clone());
        }
        if !self.may_start(&state) {
            return None;
        }
        let started = Instant::now();
        let (sender, answer) = watch::channel(None);
        let running = Running { started, answer };
        state.tried = Some(started);
        state.running = Some(running.clone());

        let request = client.get(&self.source.url);
        let shared = Arc::clone(&self.state);
        let limit = self.source.limit;
        let (name, uses_max_age) = (self.source.name, self.source.uses_max_age);
        runtime.spawn(async move {
            let answer = fetch(request).await;
            // The next pause starts now: a caller that waited for a failed
            // request does not start another one.
            let ended = Instant::now();
            match answer {
                Ok((set, max_age)) => {
                    let set = Arc::new(set);
                    if let Ok(mut state) = shared.write() {
                        state.set = Some(Arc::clone(&set));
                        state.fetched = Some(ended);
                        state.fresh_for = max_age.filter(|_| uses_max_age);
                        state.tried = Some(ended);
                        state.failures = 0;
                        state.running = None;
                    }
                    sender.send_replace(Some(set));
                }
                Err(error) => {
                    // The old set stays. Without a key the token is refused.
                    eprintln!("weave-firebase: the {name} keys did not load: {error}");
                    if let Ok(mut state) = shared.write() {
                        state.tried = Some(ended);
                        if usable(&state, limit).is_none() {
                            state.failures = state.failures.saturating_add(1);
                        }
                        state.running = None;
                    }
                }
            }
        });
        Some(running)
    }

    /// The key with this `kid`, and whether the key set is fresh.
    fn look(&self, kid: &str) -> (Option<Jwk>, bool) {
        let Ok(state) = self.state.read() else {
            return (None, false);
        };
        let age = state.fetched.map(|at| at.elapsed());
        let set = usable(&state, self.source.limit);
        let found = set.and_then(|set| set.find(kid)).cloned();
        let fresh_for = state.fresh_for.unwrap_or(self.source.fresh);
        (found, age.is_some_and(|age| age < fresh_for))
    }

    /// Whether the pause after the last request is over.
    fn may_start(&self, state: &State) -> bool {
        let pause = pause(usable(state, self.source.limit).is_some(), state.failures);
        state.tried.is_none_or(|at| at.elapsed() >= pause)
    }
}

/// The pause after the last request, with or without a usable key set.
fn pause(usable: bool, failures: u32) -> Duration {
    if usable {
        return PAUSE;
    }
    // 6 doublings are more than `PAUSE`.
    let doublings = failures.saturating_sub(1).min(6);
    (FIRST_PAUSE * (1 << doublings)).min(PAUSE)
}

/// The key set, when it is not older than `limit`.
fn usable(state: &State, limit: Duration) -> Option<&JwkSet> {
    // A fixed key set has no age.
    let age = state.fetched.map(|at| at.elapsed());
    state
        .set
        .as_deref()
        .filter(|_| age.is_none_or(|age| age < limit))
}

/// The settings of the HTTP client for the keys.
fn builder() -> reqwest::ClientBuilder {
    reqwest::Client::builder()
        .timeout(TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
}

/// The HTTP client for the keys. `None` when it cannot be built: a client
/// without these settings does not replace it, and each token is refused.
fn client(builder: reqwest::ClientBuilder) -> Option<reqwest::Client> {
    builder
        .build()
        .inspect_err(|error| {
            eprintln!("weave-firebase: the client for the keys did not start: {error}");
        })
        .ok()
}

/// The key set, and the `max-age` of the answer within its limits.
async fn fetch(request: reqwest::RequestBuilder) -> Result<(JwkSet, Option<Duration>), String> {
    let text = |error: reqwest::Error| error.to_string();
    let mut response = request.send().await.map_err(text)?;
    // Also a redirect: the client does not follow it.
    if !response.status().is_success() {
        return Err(format!("the status is {}", response.status()));
    }
    let max_age = response
        .headers()
        .get(reqwest::header::CACHE_CONTROL)
        .and_then(|value| value.to_str().ok())
        .and_then(max_age);
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(text)? {
        if body.len() + chunk.len() > MAX_ANSWER {
            return Err("the answer is too large".to_owned());
        }
        body.extend_from_slice(&chunk);
    }
    let set = serde_json::from_slice(&body).map_err(|error| error.to_string())?;
    Ok((set, max_age))
}

/// The `max-age` of a `Cache-Control` value, within the limits.
fn max_age(header: &str) -> Option<Duration> {
    header.split(',').find_map(|directive| {
        let (name, value) = directive.trim().split_once('=')?;
        if !name.eq_ignore_ascii_case("max-age") {
            return None;
        }
        let seconds = value.trim().parse().ok()?;
        Some(Duration::from_secs(seconds).clamp(MIN_MAX_AGE, MAX_MAX_AGE))
    })
}

#[cfg(test)]
mod tests {
    use std::pin::pin;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::task::{Context, Poll, Waker};

    use axum::Router;
    use axum::body::Body;
    use axum::http::StatusCode;
    use axum::routing::get;
    use tokio::net::TcpListener;
    use tokio::sync::watch;
    use tokio::task::JoinHandle;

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
        settle(&keys).await;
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
        settle(&keys).await;
        assert_eq!(hits.load(Ordering::SeqCst), 2);
        assert!(keys.find("k1").await.is_some());

        server.abort();
    }

    #[tokio::test]
    async fn a_poisoned_cache_cannot_authorize_or_start_a_refresh() {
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
        let client = keys.client.as_ref().expect("client");
        assert!(keys.join_or_start(client).is_none());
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
            settle(&keys).await;
            assert_eq!(hits.load(Ordering::SeqCst), 1, "{header} at {fresh}");
            age(&keys, old);
            assert!(keys.find("k1").await.is_some());
            settle(&keys).await;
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
        settle(&keys).await;
        age(&keys, 24 * 3600 + 60);
        assert!(keys.find("k1").await.is_none());
        // Also while no new request starts.
        assert!(keys.find("k1").await.is_none());
    }

    #[tokio::test]
    async fn old_app_check_keys_stay_usable_for_24_hours_and_no_longer() {
        let (url, hits) = key_server("", Duration::ZERO, 1).await;
        let keys = Keys::remote_at(url);
        assert!(keys.find("k1").await.is_some());
        age(&keys, 24 * 3600 - 60);
        assert!(keys.find("k1").await.is_some());
        settle(&keys).await;
        assert_eq!(hits.load(Ordering::SeqCst), 2);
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
        settle(&keys).await;
        assert_eq!(hits.load(Ordering::SeqCst), 1);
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

    /// Serves `router` on a local port. The result is its address.
    async fn serve(router: Router) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        address
    }

    #[tokio::test]
    async fn a_key_that_google_removes_is_gone_after_the_next_request() {
        let hits = Arc::new(AtomicUsize::new(0));
        let router = Router::new().route(
            "/jwks",
            get(move || {
                let kid = if hits.fetch_add(1, Ordering::SeqCst) == 0 {
                    "k1"
                } else {
                    "k2"
                };
                let body =
                    format!(r#"{{"keys":[{{"kty":"RSA","kid":"{kid}","n":"AQAB","e":"AQAB"}}]}}"#);
                async move { ([("cache-control", "max-age=600")], body) }
            }),
        );
        let keys = Keys::firebase_auth_at(format!("{}/jwks", serve(router).await));
        assert!(keys.find("k1").await.is_some());
        age(&keys, 601);
        assert!(keys.find("k1").await.is_none());
        assert!(keys.find("k2").await.is_some());
    }

    #[tokio::test]
    async fn a_redirect_is_not_followed() {
        let router = Router::new()
            .route(
                "/jwks",
                get(|| async { (StatusCode::FOUND, [("location", "/other")]) }),
            )
            .route(
                "/other",
                get(|| async { r#"{"keys":[{"kty":"RSA","kid":"k1","n":"AQAB","e":"AQAB"}]}"# }),
            );
        let url = format!("{}/jwks", serve(router).await);
        assert!(
            Keys::firebase_auth_at(url.clone())
                .find("k1")
                .await
                .is_none()
        );
        assert!(Keys::remote_at(url).find("k1").await.is_none());
    }

    #[tokio::test]
    async fn the_clients_of_google_refuse_plain_http() {
        let router = Router::new().route("/jwks", get(|| async { "{}" }));
        let url = format!("{}/jwks", serve(router).await);
        for keys in [Keys::remote(), Keys::firebase_auth()] {
            let client = keys.client.expect("client");
            assert!(client.get(&url).send().await.is_err());
        }
    }

    #[tokio::test]
    async fn an_answer_that_is_too_large_is_refused() {
        // With and without a `content-length`.
        for chunked in [false, true] {
            let router = Router::new().route(
                "/jwks",
                get(move || async move {
                    let set = format!(
                        r#"{{"keys":[{{"kty":"RSA","kid":"k1","n":"AQAB","e":"AQAB"}}]}}{}"#,
                        " ".repeat(64 * 1024)
                    );
                    if chunked {
                        let stream = futures_util::stream::iter([Ok::<_, std::io::Error>(set)]);
                        Body::from_stream(stream)
                    } else {
                        Body::from(set)
                    }
                }),
            );
            let url = format!("{}/jwks", serve(router).await);
            let found = Keys::firebase_auth_at(url).find("k1").await;
            assert!(found.is_none(), "chunked: {chunked}");
        }
    }

    #[test]
    fn a_client_that_cannot_be_built_is_not_replaced() {
        // A line feed is not allowed in a header, so the build fails.
        assert!(client(reqwest::Client::builder().user_agent("\n")).is_none());
    }

    /// What the fake key server does with a request.
    #[derive(Clone, Copy, PartialEq)]
    enum Mode {
        /// Answers with the key of this `kid`.
        Serve(&'static str),
        Fail,
        /// Keeps the request until the mode changes.
        Hang,
    }

    /// A key server that hangs, fails and recovers. The result is its URL, the
    /// number of requests and the switch of its mode.
    async fn fake_server(mode: Mode) -> (String, Arc<AtomicUsize>, watch::Sender<Mode>) {
        let hits = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&hits);
        let (switch, modes) = watch::channel(mode);
        let router = Router::new().route(
            "/jwks",
            get(move || {
                count.fetch_add(1, Ordering::SeqCst);
                let mut modes = modes.clone();
                async move {
                    let mode = *modes.wait_for(|mode| *mode != Mode::Hang).await.unwrap();
                    match mode {
                        Mode::Serve(kid) => (
                            StatusCode::OK,
                            format!(
                                r#"{{"keys":[{{"kty":"RSA","kid":"{kid}","n":"AQAB","e":"AQAB"}}]}}"#
                            ),
                        ),
                        _ => (StatusCode::SERVICE_UNAVAILABLE, String::new()),
                    }
                }
            }),
        );
        let url = format!("{}/jwks", serve(router).await);
        (url, hits, switch)
    }

    /// Waits until no request for the key set runs.
    async fn settle(keys: &Keys) {
        let running = keys.state.read().unwrap().running.clone();
        if let Some(mut running) = running {
            // It gets the new set, or closes.
            let _ = running.answer.wait_for(Option::is_some).await;
        }
    }

    /// Waits until the server has this many requests.
    async fn reach(hits: &AtomicUsize, count: usize) {
        tokio::time::timeout(Duration::from_secs(5), async {
            while hits.load(Ordering::SeqCst) < count {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("request");
    }

    /// The key, when it comes without a wait for the hung server.
    async fn at_once(keys: &Keys, kid: &str) -> Option<Jwk> {
        tokio::time::timeout(Duration::from_secs(1), keys.find(kid))
            .await
            .expect("the request waited for the key server")
    }

    /// Makes the last request this old. The age of the key set stays.
    fn since_last_try(keys: &Keys, past: Duration) {
        keys.state.write().unwrap().tried = Some(Instant::now() - past);
    }

    /// The two kinds of keys from a key server.
    const SOURCES: [fn(String) -> Keys; 2] = [Keys::firebase_auth_at, Keys::remote_at];

    /// Keys that hold the key `k1` of a fake server.
    async fn loaded(new: fn(String) -> Keys) -> (Arc<Keys>, Arc<AtomicUsize>, watch::Sender<Mode>) {
        let (url, hits, mode) = fake_server(Mode::Serve("k1")).await;
        let keys = Arc::new(new(url));
        assert!(keys.find("k1").await.is_some());
        (keys, hits, mode)
    }

    /// Looks up `kid` 50 times at once.
    fn look_up_together(keys: &Arc<Keys>, kid: &'static str) -> Vec<JoinHandle<Option<Jwk>>> {
        (0..50)
            .map(|_| {
                let keys = Arc::clone(keys);
                tokio::spawn(async move { keys.find(kid).await })
            })
            .collect()
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_removed_key_is_refused_while_a_healthy_key_server_answers() {
        for new in SOURCES {
            let (keys, hits, mode) = loaded(new).await;
            mode.send_replace(Mode::Hang);
            age(&keys, 7 * 3600);
            let tasks = look_up_together(&keys, "k1");
            reach(&hits, 2).await;
            tokio::time::sleep(Duration::from_millis(200)).await;
            mode.send_replace(Mode::Serve("k2"));
            for task in tasks {
                assert!(task.await.unwrap().is_none());
            }
            assert_eq!(hits.load(Ordering::SeqCst), 2);
        }
    }

    #[tokio::test]
    async fn the_first_token_after_a_long_idle_time_waits_for_the_new_set() {
        for (new, idle) in SOURCES.into_iter().zip([23 * 3600, 30 * 24 * 3600]) {
            let (keys, _, mode) = loaded(new).await;
            mode.send_replace(Mode::Serve("k2"));
            age(&keys, idle);
            assert!(keys.find("k1").await.is_none());
            assert!(keys.find("k2").await.is_some());
        }
    }

    #[tokio::test]
    async fn a_hung_key_server_delays_a_known_key_for_2_seconds_and_no_longer() {
        let check = |new| async move {
            let (keys, hits, mode) = loaded(new).await;
            mode.send_replace(Mode::Hang);
            age(&keys, 7 * 3600);
            let start = Instant::now();
            for task in look_up_together(&keys, "k1") {
                assert!(task.await.unwrap().is_some());
            }
            let waited = start.elapsed();
            assert!(waited >= Duration::from_millis(1900), "{waited:?}");
            // Far below the time limit of the request.
            assert!(waited < Duration::from_secs(8), "{waited:?}");

            // The request still runs. No caller waits for it again, and no
            // other request starts.
            since_last_try(&keys, Duration::from_secs(3600));
            for _ in 0..20 {
                assert!(at_once(&keys, "k1").await.is_some());
            }
            assert_eq!(hits.load(Ordering::SeqCst), 2);

            mode.send_replace(Mode::Serve("k2"));
            settle(&keys).await;
            assert!(keys.find("k2").await.is_some());
            assert!(keys.find("k1").await.is_none());
            assert_eq!(hits.load(Ordering::SeqCst), 2);
        };
        let [auth, app_check] = SOURCES;
        tokio::join!(check(auth), check(app_check));
    }

    #[tokio::test]
    async fn a_failed_request_gives_the_old_key_at_once() {
        for new in SOURCES {
            let (keys, hits, mode) = loaded(new).await;
            mode.send_replace(Mode::Fail);
            age(&keys, 7 * 3600);
            assert!(at_once(&keys, "k1").await.is_some());
            // The caller waited for the request.
            assert_eq!(hits.load(Ordering::SeqCst), 2);
            // In the pause no request starts, so there is nothing to wait for.
            mode.send_replace(Mode::Hang);
            since_last_try(&keys, Duration::from_secs(50));
            assert!(at_once(&keys, "k1").await.is_some());
            settle(&keys).await;
            assert_eq!(hits.load(Ordering::SeqCst), 2);
        }
    }

    #[tokio::test]
    async fn a_new_set_is_fresh_again() {
        for new in SOURCES {
            let (keys, hits, _mode) = loaded(new).await;
            age(&keys, 7 * 3600);
            assert!(keys.find("k1").await.is_some());
            settle(&keys).await;
            assert_eq!(hits.load(Ordering::SeqCst), 2);
            since_last_try(&keys, Duration::from_secs(61));
            assert!(keys.find("k1").await.is_some());
            settle(&keys).await;
            assert_eq!(hits.load(Ordering::SeqCst), 2);
        }
    }

    #[tokio::test]
    async fn failures_with_usable_keys_do_not_lengthen_the_pauses_without_them() {
        let (keys, hits, mode) = loaded(Keys::firebase_auth_at).await;
        mode.send_replace(Mode::Fail);
        for _ in 0..5 {
            age(&keys, 3601);
            assert!(keys.find("k1").await.is_some());
            settle(&keys).await;
        }
        age(&keys, 24 * 3600 + 60);
        assert!(keys.find("k1").await.is_none());
        assert_eq!(hits.load(Ordering::SeqCst), 7);
        since_last_try(&keys, Duration::from_secs(1));
        assert!(keys.find("k1").await.is_none());
        assert_eq!(hits.load(Ordering::SeqCst), 8);
    }

    #[tokio::test]
    async fn a_failed_background_request_keeps_the_old_key_and_waits_a_minute() {
        let (url, hits, mode) = fake_server(Mode::Serve("k1")).await;
        let keys = Keys::firebase_auth_at(url);
        assert!(keys.find("k1").await.is_some());

        mode.send_replace(Mode::Fail);
        age(&keys, 3601);
        assert!(keys.find("k1").await.is_some());
        settle(&keys).await;
        assert_eq!(hits.load(Ordering::SeqCst), 2);
        since_last_try(&keys, Duration::from_secs(30));
        assert!(keys.find("k1").await.is_some());
        assert!(keys.find("unknown").await.is_none());
        settle(&keys).await;
        assert_eq!(hits.load(Ordering::SeqCst), 2);

        mode.send_replace(Mode::Serve("k2"));
        since_last_try(&keys, PAUSE);
        assert!(keys.find("k1").await.is_none());
        assert!(keys.find("k2").await.is_some());
        assert!(keys.find("k1").await.is_none());
        assert_eq!(hits.load(Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn an_unknown_kid_waits_for_the_request_that_runs() {
        let (url, hits, mode) = fake_server(Mode::Serve("k1")).await;
        let keys = Arc::new(Keys::firebase_auth_at(url));
        assert!(keys.find("k1").await.is_some());

        mode.send_replace(Mode::Hang);
        age(&keys, 3601);
        assert!(keys.find("k1").await.is_some());
        reach(&hits, 2).await;
        let new_kid = tokio::spawn({
            let keys = Arc::clone(&keys);
            async move { keys.find("k2").await }
        });
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(!new_kid.is_finished());
        mode.send_replace(Mode::Serve("k2"));
        assert!(new_kid.await.unwrap().is_some());
        assert_eq!(hits.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn the_pauses_double_up_to_a_minute() {
        let without_keys = [0, 1, 2, 3, 4, 5, 6, 7, 8, u32::MAX].map(|n| pause(false, n).as_secs());
        assert_eq!(without_keys, [1, 1, 2, 4, 8, 16, 32, 60, 60, 60]);
        assert_eq!(pause(true, 0), PAUSE);
        assert_eq!(pause(true, u32::MAX), PAUSE);
        assert_eq!(PAUSE, Duration::from_secs(60));
    }

    #[tokio::test]
    async fn without_a_key_the_next_try_comes_sooner_and_then_less_often() {
        let (url, hits, mode) = fake_server(Mode::Fail).await;
        let keys = Keys::firebase_auth_at(url);
        assert!(keys.find("k1").await.is_none());
        assert_eq!(hits.load(Ordering::SeqCst), 1);

        for (n, seconds) in [1, 2, 4, 8, 16, 32, 60, 60].into_iter().enumerate() {
            let pause = Duration::from_secs(seconds);
            // Half of a short pause is too little time for a slow machine. The
            // exact values are in `the_pauses_double_up_to_a_minute`.
            if seconds >= 8 {
                since_last_try(&keys, pause / 2);
                assert!(keys.find("k1").await.is_none());
                assert_eq!(hits.load(Ordering::SeqCst), n + 1, "before {pause:?}");
            }
            since_last_try(&keys, pause);
            assert!(keys.find("k1").await.is_none());
            assert_eq!(hits.load(Ordering::SeqCst), n + 2, "after {pause:?}");
        }

        mode.send_replace(Mode::Serve("k1"));
        since_last_try(&keys, PAUSE);
        assert!(keys.find("k1").await.is_some());

        // With keys, an unknown `kid` waits a minute as before.
        since_last_try(&keys, Duration::from_secs(30));
        assert!(keys.find("unknown").await.is_none());
        assert_eq!(hits.load(Ordering::SeqCst), 10);

        // Past the limit there is no usable key, and the pauses start again.
        mode.send_replace(Mode::Fail);
        age(&keys, 24 * 3600 + 60);
        assert!(keys.find("k1").await.is_none());
        assert_eq!(hits.load(Ordering::SeqCst), 11);
        since_last_try(&keys, Duration::from_secs(1));
        assert!(keys.find("k1").await.is_none());
        assert_eq!(hits.load(Ordering::SeqCst), 12);
    }

    #[tokio::test]
    async fn callers_that_waited_for_a_failed_request_do_not_start_another() {
        let (url, hits, mode) = fake_server(Mode::Hang).await;
        let keys = Arc::new(Keys::firebase_auth_at(url));
        let tasks: Vec<_> = (0..20)
            .map(|_| {
                let keys = Arc::clone(&keys);
                tokio::spawn(async move { keys.find("k1").await })
            })
            .collect();
        reach(&hits, 1).await;
        // As if the request had run for longer than each pause.
        since_last_try(&keys, Duration::from_secs(100));
        mode.send_replace(Mode::Fail);
        for task in tasks {
            assert!(task.await.unwrap().is_none());
        }
        assert_eq!(hits.load(Ordering::SeqCst), 1);
    }

    /// The time of the test is paused: it moves on when nothing else can run.
    #[tokio::test(start_paused = true)]
    async fn a_request_to_a_hung_key_server_has_a_time_limit() {
        let (url, _, _mode) = fake_server(Mode::Hang).await;
        let keys = Keys::firebase_auth_at(url);
        assert!(keys.find("k1").await.is_none());
        // The request has ended, not only the wait of the caller.
        let state = keys.state.read().unwrap();
        assert!(state.tried.is_some());
        assert!(state.running.is_none(), "the request has no time limit");
    }

    #[tokio::test]
    async fn a_key_that_passes_its_limit_during_the_wait_is_refused() {
        // The time of the key set is not the paused time of tokio, so this test
        // waits for real. The first look has 1 second to run before the limit,
        // and the wait ends 1 second after it.
        let check = |new: fn(String) -> Keys| async move {
            let keys = new("http://127.0.0.1/unused".into());
            {
                let mut state = keys.state.write().unwrap();
                state.set = Some(Arc::new(set_of("k1")));
                state.fetched = Some(Instant::now() - (LIMIT - Duration::from_secs(1)));
            }
            let _request = pending_request(&keys);
            let start = Instant::now();
            assert!(keys.find("k1").await.is_none());
            // The wait was the one for a known key.
            let waited = start.elapsed();
            assert!(waited < WAIT - Duration::from_secs(3), "{waited:?}");
        };
        let [auth, app_check] = SOURCES;
        tokio::join!(check(auth), check(app_check));
    }

    /// Puts a request that started now into the state. It gets an answer only
    /// from the returned sender, and its channel closes when that is dropped.
    fn pending_request(keys: &Keys) -> watch::Sender<Option<Arc<JwkSet>>> {
        let (sender, answer) = watch::channel(None);
        let started = Instant::now();
        let mut state = keys.state.write().unwrap();
        state.tried = Some(started);
        state.running = Some(Running { started, answer });
        sender
    }

    /// A key set with the key of this `kid`.
    fn set_of(kid: &str) -> JwkSet {
        serde_json::from_str(&format!(
            r#"{{"keys":[{{"kty":"RSA","kid":"{kid}","n":"AQAB","e":"AQAB"}}]}}"#
        ))
        .unwrap()
    }

    /// Polls a lookup one time, with no tokio runtime.
    fn find_outside_a_runtime(keys: &Keys, kid: &str) -> Option<Jwk> {
        assert!(tokio::runtime::Handle::try_current().is_err());
        let mut context = Context::from_waker(Waker::noop());
        match pin!(keys.find(kid)).poll(&mut context) {
            Poll::Ready(found) => found,
            Poll::Pending => panic!("a lookup outside a runtime waited"),
        }
    }

    #[test]
    fn a_lookup_outside_a_runtime_refuses_an_unknown_key_and_leaves_no_request() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let (url, hits) = runtime.block_on(key_server("", Duration::ZERO, usize::MAX));
        let keys = Keys::remote_at(url);

        assert!(find_outside_a_runtime(&keys, "k1").is_none());
        assert!(!keys.state.is_poisoned());
        {
            let state = keys.state.read().unwrap();
            assert!(state.running.is_none());
            assert!(state.tried.is_none());
        }
        assert!(runtime.block_on(keys.find("k1")).is_some());
        assert_eq!(hits.load(Ordering::SeqCst), 1);

        // A usable old key still passes. An unknown one does not wait for a
        // request that another runtime runs.
        age(&keys, 7 * 3600);
        assert!(find_outside_a_runtime(&keys, "k1").is_some());
        let _request = pending_request(&keys);
        assert!(find_outside_a_runtime(&keys, "k1").is_some());
        assert!(find_outside_a_runtime(&keys, "k2").is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn an_unknown_kid_does_not_wait_for_ever_for_a_request() {
        for new in SOURCES {
            let keys = new("http://127.0.0.1/unused".into());
            let _request = pending_request(&keys);
            let start = tokio::time::Instant::now();
            let found = tokio::time::timeout(TIMEOUT * 3, keys.find("k1")).await;
            assert!(found.expect("the wait has no limit").is_none());
            let waited = start.elapsed();
            assert!(waited > TIMEOUT, "{waited:?}");
            assert!(waited < TIMEOUT + Duration::from_secs(2), "{waited:?}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn the_wait_for_an_unknown_kid_starts_when_its_lookup_starts() {
        let keys = Keys::remote_at("http://127.0.0.1/unused".into());
        let request = pending_request(&keys);
        // The request has started long ago, for example before the platform
        // stopped the CPU.
        keys.state
            .write()
            .unwrap()
            .running
            .as_mut()
            .unwrap()
            .started = Instant::now() - Duration::from_secs(3600);
        let answer = async {
            tokio::time::sleep(Duration::from_secs(5)).await;
            request.send_replace(Some(Arc::new(set_of("k1"))));
        };
        let (found, ()) = tokio::join!(keys.find("k1"), answer);
        assert!(found.is_some());
    }

    #[tokio::test(start_paused = true)]
    async fn a_known_key_waits_2_seconds_from_the_start_of_the_request() {
        for new in SOURCES {
            let keys = new("http://127.0.0.1/unused".into());
            {
                let mut state = keys.state.write().unwrap();
                state.set = Some(Arc::new(set_of("k1")));
                state.fetched = Some(Instant::now() - Duration::from_secs(7 * 3600));
            }
            let _request = pending_request(&keys);
            let start = tokio::time::Instant::now();
            assert!(keys.find("k1").await.is_some());
            let waited = start.elapsed();
            assert!(waited > Duration::from_millis(1500), "{waited:?}");
            assert!(waited < Duration::from_millis(2500), "{waited:?}");
        }
    }

    #[tokio::test]
    async fn a_closed_request_is_replaced_by_a_new_one() {
        let (url, hits) = key_server("", Duration::ZERO, usize::MAX).await;
        let keys = Keys::remote_at(url);
        // As a task leaves it that did not end normally.
        drop(pending_request(&keys));
        keys.state.write().unwrap().tried = None;
        assert!(keys.find("k1").await.is_some());
        assert_eq!(hits.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn the_pause_starts_when_a_failed_request_ends() {
        for new in SOURCES {
            let (keys, hits, mode) = loaded(new).await;
            mode.send_replace(Mode::Hang);
            age(&keys, 7 * 3600);
            let lookup = tokio::spawn({
                let keys = Arc::clone(&keys);
                async move { keys.find("unknown").await }
            });
            reach(&hits, 2).await;
            // As if the request had run for longer than the pause.
            since_last_try(&keys, Duration::from_secs(3600));
            mode.send_replace(Mode::Fail);
            assert!(lookup.await.unwrap().is_none());
            assert!(keys.find("unknown").await.is_none());
            settle(&keys).await;
            assert_eq!(hits.load(Ordering::SeqCst), 2);
        }
    }

    #[tokio::test]
    async fn a_request_that_ended_after_the_first_look_is_seen() {
        let (keys, hits, _mode) = loaded(Keys::remote_at).await;
        let client = keys.client.as_ref().expect("client");
        // The first look found nothing. The set has come since, and the pause
        // lets no new request start.
        assert!(keys.refresh(client, "k1", None).await.is_some());
        assert_eq!(hits.load(Ordering::SeqCst), 1);
    }
}
