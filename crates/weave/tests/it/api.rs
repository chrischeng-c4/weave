//! The routes of `App::api`: a small backend below `/api/*` (ADR 0037).

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::header::{
    ALLOW, CACHE_CONTROL, CONTENT_ENCODING, CONTENT_LENGTH, CONTENT_TYPE, COOKIE, HOST, ORIGIN,
    SET_COOKIE,
};
use axum::http::{HeaderName, Method};
use axum::middleware::{Next, from_fn};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, delete, get, post, put};
use axum::{Extension, Form, Json, Router};
use serde::{Deserialize, Serialize};
use weave::{Cookie, SameSite, ServerFnError, Sessions, SigningKey};

use super::*;

const LONG: Duration = Duration::from_secs(3600);

#[derive(Serialize, Deserialize)]
struct Login {
    user: String,
}

#[derive(Serialize, Deserialize, Debug, PartialEq)]
struct Note {
    by: String,
    text: String,
}

#[derive(Clone)]
struct Prefix(&'static str);

fn sessions() -> Sessions {
    Sessions::new(SigningKey::from_base64("AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=").unwrap())
}

/// The `cookie` header of a browser that got this cookie.
fn signed_in(user: &str) -> String {
    let login = Login {
        user: user.to_owned(),
    };
    let response = (sessions().start(&login).unwrap(), "").into_response();
    let set = text(response.headers(), SET_COOKIE).to_owned();
    set.split(';').next().unwrap().to_owned()
}

struct Answer {
    status: StatusCode,
    headers: HeaderMap,
    body: String,
}

impl Answer {
    /// Checks that it is an error of Weave: the status, JSON with the fields of
    /// `ServerFnError`, and nothing that a cache keeps. Gives the message.
    #[track_caller]
    fn error(&self, status: u16) -> String {
        assert_eq!(self.status.as_u16(), status, "{}", self.body);
        assert_eq!(text(&self.headers, CONTENT_TYPE), "application/json");
        assert_eq!(text(&self.headers, CACHE_CONTROL), "no-store");
        let length = text(&self.headers, CONTENT_LENGTH);
        assert!(length.is_empty() || length == self.body.len().to_string());
        let fields: serde_json::Value = serde_json::from_str(&self.body).expect("JSON");
        assert_eq!(fields.as_object().map(serde_json::Map::len), Some(2));
        let error: ServerFnError = serde_json::from_str(&self.body).expect("the fields");
        assert_eq!(error.status(), status);
        assert!(!error.message().is_empty());
        error.message().to_owned()
    }
}

async fn ask(
    app: App,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: impl Into<Body>,
) -> Answer {
    let mut request = Request::builder().method(method).uri(path);
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let request = request.body(body.into()).expect("a request");
    let response = app.into_router().oneshot(request).await.unwrap();
    let (parts, body) = response.into_parts();
    let bytes = body.collect().await.expect("the body").to_bytes();
    Answer {
        status: parts.status,
        headers: parts.headers,
        body: String::from_utf8(bytes.to_vec()).expect("UTF-8"),
    }
}

const JSON: (&str, &str) = ("content-type", "application/json");

fn page() -> View {
    view! { <p>"a page"</p> }
}

// The first criterion: the session, the state, JSON and a cookie.

async fn write_note(
    Extension(prefix): Extension<Prefix>,
    Extension(sessions): Extension<Sessions>,
    State(suffix): State<&'static str>,
    Path(id): Path<u32>,
    headers: HeaderMap,
    Json(text): Json<String>,
) -> Result<(Cookie, Json<Note>), StatusCode> {
    let login: Login = sessions.read(&headers).ok_or(StatusCode::UNAUTHORIZED)?;
    let note = Note {
        by: login.user,
        text: format!("{} {id} {text}{suffix}", prefix.0),
    };
    Ok((Cookie::new("last", &id.to_string()), Json(note)))
}

fn notes() -> App {
    let router = Router::new()
        .route("/api/notes/{id}", post(write_note))
        .with_state("!");
    App::new()
        .state(Prefix("note"))
        .sessions(sessions())
        .route("/", async |_| page())
        .api(router)
}

#[tokio::test]
async fn a_route_reads_the_session_the_state_and_json_and_answers_json_and_a_cookie() {
    let cookie = signed_in("ada");
    let cases = [
        (notes(), "/api/notes/7"),
        // A proxy takes the prefix away.
        (notes().base_path("/team"), "/api/notes/7"),
        (notes().base_path_nested("/team"), "/team/api/notes/7"),
    ];
    for (app, path) in cases {
        let headers = [JSON, ("cookie", cookie.as_str())];
        let answer = ask(app, "POST", path, &headers, "\"tea\"").await;
        assert_eq!(answer.status, StatusCode::OK, "{path}: {}", answer.body);
        assert_eq!(text(&answer.headers, CONTENT_TYPE), "application/json");
        assert_eq!(answer.body, r#"{"by":"ada","text":"note 7 tea!"}"#);
        assert_eq!(
            text(&answer.headers, SET_COOKIE),
            "last=7; Path=/; HttpOnly; Secure; SameSite=Lax"
        );
        assert_eq!(text(&answer.headers, CACHE_CONTROL), "no-store");
    }
}

#[tokio::test]
async fn a_route_without_a_valid_session_gives_its_own_answer() {
    let forged = signed_in("ada").replace("v1.", "v1.9");
    for headers in [vec![JSON], vec![JSON, ("cookie", forged.as_str())]] {
        let answer = ask(notes(), "POST", "/api/notes/7", &headers, "\"tea\"").await;
        assert_eq!(answer.status, StatusCode::UNAUTHORIZED);
        // The error of the handler, as it wrote it.
        assert_eq!(answer.body, "");
        assert_eq!(text(&answer.headers, SET_COOKIE), "");
    }
}

#[tokio::test]
async fn a_route_starts_and_ends_a_session() {
    async fn enter(Extension(sessions): Extension<Sessions>) -> Response {
        let login = Login { user: "ben".into() };
        let theme = Cookie::new("theme", "dark; x").script_readable();
        let cookies = (sessions.start(&login).unwrap(), theme);
        (cookies.0, cookies.1, StatusCode::NO_CONTENT).into_response()
    }
    async fn leave(Extension(sessions): Extension<Sessions>) -> (Cookie, StatusCode) {
        (sessions.end(), StatusCode::NO_CONTENT)
    }
    let app = || {
        let router = Router::new().route("/api/session", post(enter).delete(leave));
        App::new().sessions(sessions()).api(router)
    };
    let answer = ask(app(), "POST", "/api/session", &[], "").await;
    assert_eq!(answer.status, StatusCode::NO_CONTENT);
    let set: Vec<_> = answer.headers.get_all(SET_COOKIE).iter().collect();
    assert_eq!(set.len(), 2, "each cookie has its own header");
    let mut sent = HeaderMap::new();
    let session = set[0].to_str().unwrap().split(';').next().unwrap();
    sent.insert(COOKIE, session.parse().unwrap());
    assert_eq!(sessions().read::<Login>(&sent).unwrap().user, "ben");
    assert_eq!(
        set[1], "theme=dark%3B%20x; Path=/; Secure; SameSite=Lax",
        "the text of a value cannot add an attribute"
    );

    let answer = ask(app(), "DELETE", "/api/session", &[], "").await;
    let removed = text(&answer.headers, SET_COOKIE);
    assert!(removed.starts_with("__Host-session=; Path=/; Max-Age=0"));
}

#[tokio::test]
async fn a_cookie_that_cannot_be_sent_gives_500_without_its_text() {
    let bad = async || {
        let cookie = Cookie::new("a", "secret")
            .same_site(SameSite::None)
            .not_secure();
        (cookie, "never sent")
    };
    let router = || Router::new().route("/api/bad", get(bad));
    for app in [App::new().api(router()), App::new().merge(router())] {
        let answer = ask(app, "GET", "/api/bad", &[], "").await;
        assert_eq!(answer.status, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(
            answer.body,
            r#"{"status":500,"message":"internal server error"}"#
        );
        assert_eq!(text(&answer.headers, SET_COOKIE), "");
        assert_eq!(text(&answer.headers, CONTENT_TYPE), "application/json");
    }
}

#[tokio::test]
async fn a_value_of_the_middleware_wins_over_the_state_of_the_app() {
    #[derive(Clone)]
    struct Other(u8);
    async fn read(
        Extension(prefix): Extension<Prefix>,
        Extension(Other(other)): Extension<Other>,
    ) -> String {
        format!("{} {other}", prefix.0)
    }
    let app = App::new()
        .state(Prefix("of the app"))
        .state(Other(3))
        .api(Router::new().route("/api/x", get(read)))
        .middleware(|router| router.layer(Extension(Prefix("of the request"))));
    let answer = ask(app, "GET", "/api/x", &[], "").await;
    assert_eq!(answer.body, "of the request 3");
}

// The second criterion: the check of the origin.

/// An app with a form action and a route for every method. It counts the
/// calls of both.
fn counted(calls: &Arc<AtomicUsize>) -> App {
    let (route, action) = (Arc::clone(calls), Arc::clone(calls));
    let handler = move || {
        route.fetch_add(1, Ordering::SeqCst);
        async { "done" }
    };
    App::new()
        .sessions(sessions())
        .route("/form", async |_| page())
        .action("/form", move |_| {
            action.fetch_add(1, Ordering::SeqCst);
            async { page() }
        })
        .api(
            Router::new().route("/api/any", any(handler.clone())).route(
                "/api/each",
                post(handler.clone())
                    .put(handler.clone())
                    .patch(handler.clone())
                    .delete(handler.clone())
                    .get(handler),
            ),
        )
}

type Headers = Vec<(&'static str, &'static str)>;

/// What another site can make a browser send. The host of the app is
/// `app.example.com`.
fn foreign() -> Vec<Headers> {
    vec![
        vec![("origin", "https://evil.example")],
        // Another subdomain gets the `Lax` cookie, and is another origin.
        vec![("origin", "https://blog.example.com")],
        vec![
            ("origin", "https://blog.example.com"),
            ("sec-fetch-site", "same-site"),
        ],
        vec![("origin", "https://app.example.com.evil.example")],
        vec![("origin", "https://app.example.com:8443")],
        vec![("origin", "null")],
        vec![("origin", "null"), ("sec-fetch-site", "same-origin")],
        vec![("origin", "")],
        vec![
            ("origin", "https://app.example.com"),
            ("sec-fetch-site", "cross-site"),
        ],
        vec![("sec-fetch-site", "cross-site")],
        vec![("sec-fetch-site", "same-site")],
        vec![("sec-fetch-site", "")],
        vec![("sec-fetch-site", "Same-Origin")],
        // The headers that a proxy or a framework reads give no way around.
        vec![
            ("origin", "https://evil.example"),
            ("x-forwarded-host", "evil.example"),
            ("x-http-method-override", "GET"),
        ],
    ]
}

/// What the pages of the app itself, or a client that is no browser, send.
fn own() -> Vec<Headers> {
    vec![
        vec![],
        vec![("origin", "https://app.example.com")],
        vec![("origin", "https://APP.example.com:443")],
        vec![
            ("origin", "https://app.example.com"),
            ("sec-fetch-site", "same-origin"),
        ],
        vec![("sec-fetch-site", "same-origin")],
        vec![("sec-fetch-site", "none")],
    ]
}

const METHODS: [&str; 8] = [
    "POST", "PUT", "PATCH", "DELETE", "TRACE", "PURGE", "PROPFIND", "get",
];

fn on_host<'a>(headers: &[(&'a str, &'a str)], cookie: &'a str) -> Vec<(&'a str, &'a str)> {
    let mut all = vec![("host", "app.example.com"), ("cookie", cookie)];
    all.extend_from_slice(headers);
    all
}

#[tokio::test]
async fn a_change_from_another_origin_gets_403_and_the_handler_does_not_run() {
    let cookie = signed_in("ada");
    let calls = Arc::new(AtomicUsize::new(0));
    for method in METHODS {
        for headers in foreign() {
            let path = if ["POST", "PUT", "PATCH", "DELETE"].contains(&method) {
                "/api/each"
            } else {
                "/api/any"
            };
            let sent = on_host(&headers, &cookie);
            let answer = ask(counted(&calls), method, path, &sent, "").await;
            let message = answer.error(403);
            assert_eq!(message, "this request does not come from this site");
            assert_eq!(calls.load(Ordering::SeqCst), 0, "{method} {headers:?}");
        }
    }
}

#[tokio::test]
async fn a_change_from_this_site_or_from_no_browser_runs_the_handler() {
    let cookie = signed_in("ada");
    for method in METHODS {
        for headers in own() {
            let calls = Arc::new(AtomicUsize::new(0));
            let sent = on_host(&headers, &cookie);
            let answer = ask(counted(&calls), method, "/api/any", &sent, "").await;
            assert_eq!(answer.status, StatusCode::OK, "{method} {headers:?}");
            assert_eq!(calls.load(Ordering::SeqCst), 1, "{method} {headers:?}");
        }
    }
}

#[tokio::test]
async fn a_read_has_no_check_and_no_cors_header() {
    for method in ["GET", "HEAD", "OPTIONS"] {
        for headers in foreign() {
            let calls = Arc::new(AtomicUsize::new(0));
            let answer = ask(counted(&calls), method, "/api/any", &headers, "").await;
            assert_eq!(answer.status, StatusCode::OK, "{method} {headers:?}");
            assert_eq!(calls.load(Ordering::SeqCst), 1);
            let cors = answer.headers.keys().map(HeaderName::as_str);
            assert!(
                !cors
                    .into_iter()
                    .any(|name| name.starts_with("access-control"))
            );
        }
    }
}

#[tokio::test]
async fn a_header_that_is_not_text_is_refused() {
    for name in [ORIGIN, HeaderName::from_static("sec-fetch-site")] {
        let calls = Arc::new(AtomicUsize::new(0));
        let request = Request::post("/api/any")
            .header(name, &b"https://\xff"[..])
            .body(Body::empty())
            .unwrap();
        let router = counted(&calls).into_router();
        let response = router.oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        assert_eq!(calls.load(Ordering::SeqCst), 0);
    }
}

/// A form action and a route decide the same for each setup of the app.
#[tokio::test]
async fn a_route_has_the_same_check_as_a_form_action() {
    type Setup = fn(App) -> App;
    let setups: [(&str, &str, Setup); 8] = [
        ("plain", "", |app| app),
        ("behind a proxy that strips", "", |app| {
            app.base_path("/team")
        }),
        ("nested", "/team", |app| app.base_path_nested("/team")),
        // The proxy sends another `host`, so only the public origin counts.
        ("site", "", |app| {
            app.site(Site::new("https://blog.example.com").unwrap())
        }),
        ("trusted", "", |app| {
            app.security(Security::new().trust_origin("https://blog.example.com"))
        }),
        ("trusted, nested", "/team", |app| {
            app.base_path_nested("/team")
                .security(Security::none().trust_origin("https://blog.example.com"))
        }),
        ("no headers", "", |app| app.security(Security::none())),
        ("no check", "", |app| {
            app.security(Security::new().no_origin_check())
        }),
    ];
    let form = ("content-type", "application/x-www-form-urlencoded");
    for (name, prefix, setup) in setups {
        let mut refused = 0;
        for host in ["app.example.com", "10.0.0.7:3000"] {
            for headers in foreign().into_iter().chain(own()) {
                let mut sent = vec![("host", host), form];
                sent.extend(headers);
                let mut statuses = Vec::new();
                for path in ["/form", "/api/any", "/api/each"] {
                    let calls = Arc::new(AtomicUsize::new(0));
                    let path = format!("{prefix}{path}");
                    let answer = ask(setup(counted(&calls)), "POST", &path, &sent, "").await;
                    let ran = calls.load(Ordering::SeqCst) == 1;
                    assert_eq!(ran, answer.status == StatusCode::OK);
                    statuses.push(answer.status);
                }
                assert_eq!(statuses[0], statuses[1], "{name}: {sent:?}");
                assert_eq!(statuses[0], statuses[2], "{name}: {sent:?}");
                refused += usize::from(statuses[0] == StatusCode::FORBIDDEN);
            }
        }
        assert_eq!(refused == 0, name == "no check", "{name}");
    }
}

#[tokio::test]
async fn the_trusted_origin_of_a_proxy_passes_and_its_sibling_does_not() {
    let app = |calls: &Arc<AtomicUsize>| {
        let security = Security::new().trust_origin("https://www.example.com");
        counted(calls).security(security)
    };
    for (origin, expected) in [
        ("https://www.example.com", StatusCode::OK),
        ("https://blog.example.com", StatusCode::FORBIDDEN),
    ] {
        let calls = Arc::new(AtomicUsize::new(0));
        let sent = [(HOST.as_str(), "10.0.0.7"), ("origin", origin)];
        let answer = ask(app(&calls), "DELETE", "/api/each", &sent, "").await;
        assert_eq!(answer.status, expected, "{origin}");
    }
}

#[tokio::test]
async fn a_refused_request_is_not_read() {
    let router = Router::new().route("/api/x", post(async |_: Bytes| "read"));
    let never = Body::from_stream(futures_util::stream::pending::<Result<Bytes, axum::Error>>());
    let evil = [("origin", "https://evil.example")];
    let asked = ask(App::new().api(router), "POST", "/api/x", &evil, never);
    let answer = tokio::time::timeout(Duration::from_secs(20), asked)
        .await
        .expect("the server does not wait for the body");
    answer.error(403);
}

/// Each way to add a route is behind the check: a nested router, a service,
/// the fallback of a path and a second router.
#[tokio::test]
async fn each_kind_of_route_has_the_check() {
    let calls = Arc::new(AtomicUsize::new(0));
    let handler = {
        let calls = Arc::clone(&calls);
        move || {
            calls.fetch_add(1, Ordering::SeqCst);
            async { "ran" }
        }
    };
    let app = || {
        let service = tower::service_fn({
            let calls = Arc::clone(&calls);
            move |_: axum::extract::Request| {
                calls.fetch_add(1, Ordering::SeqCst);
                async { Ok::<_, std::convert::Infallible>("ran".into_response()) }
            }
        });
        let nested = Router::new().route("/x", put(handler.clone()));
        App::new()
            .api(Router::new().nest("/api/nested", nested))
            .api(
                Router::new()
                    .route_service("/api/service", service.clone())
                    .nest_service("/api/below", service)
                    .route(
                        "/api/fallback",
                        get(handler.clone()).fallback(handler.clone()),
                    ),
            )
    };
    for path in [
        "/api/nested/x",
        "/api/service",
        "/api/below/deep/path",
        "/api/fallback",
    ] {
        let evil = [("origin", "https://evil.example")];
        ask(app(), "PUT", path, &evil, "").await.error(403);
        assert_eq!(calls.swap(0, Ordering::SeqCst), 0, "{path}");
        let answer = ask(app(), "PUT", path, &[], "").await;
        assert_eq!(answer.body, "ran", "{path}");
        assert_eq!(calls.swap(0, Ordering::SeqCst), 1, "{path}");
    }
}

/// The answer 405 is behind the check too, also one of the router itself.
#[tokio::test]
async fn a_wrong_method_from_another_origin_gets_403() {
    let calls = Arc::new(AtomicUsize::new(0));
    let own = {
        let calls = Arc::clone(&calls);
        move || {
            calls.fetch_add(1, Ordering::SeqCst);
            async { (StatusCode::METHOD_NOT_ALLOWED, "own") }
        }
    };
    let router = || Router::new().route("/api/x", get(async || "x"));
    let evil = [("origin", "https://evil.example")];
    let plain = App::new().api(router());
    ask(plain, "PUT", "/api/x", &evil, "").await.error(403);

    let app = || App::new().api(router().method_not_allowed_fallback(own.clone()));
    ask(app(), "PUT", "/api/x", &evil, "").await.error(403);
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    // For this site, the answer of the router stays.
    let answer = ask(app(), "PUT", "/api/x", &[], "").await;
    assert_eq!((answer.status.as_u16(), answer.body.as_str()), (405, "own"));
}

// The third criterion: the errors, the limits and the event stream.

#[tokio::test]
async fn an_unknown_path_below_api_gives_404_as_json() {
    for method in ["GET", "POST", "DELETE", "OPTIONS", "PURGE"] {
        for path in ["/api/nope", "/api/", "/api/any/more", "/api/a%2Fb"] {
            let calls = Arc::new(AtomicUsize::new(0));
            let answer = ask(counted(&calls), method, path, &[], "").await;
            assert_eq!(answer.error(404), "there is nothing at this path");
        }
    }
    let calls = Arc::new(AtomicUsize::new(0));
    let nested = counted(&calls).base_path_nested("/team");
    ask(nested, "GET", "/team/api/nope", &[], "")
        .await
        .error(404);
}

#[tokio::test]
async fn a_head_request_for_an_unknown_path_has_no_body() {
    let calls = Arc::new(AtomicUsize::new(0));
    let answer = ask(counted(&calls), "HEAD", "/api/nope", &[], "").await;
    assert_eq!(answer.status, StatusCode::NOT_FOUND);
    assert_eq!(text(&answer.headers, CONTENT_TYPE), "application/json");
    assert_eq!(answer.body, "");
}

#[tokio::test]
async fn paths_beside_api_keep_the_404_page() {
    let app = || {
        App::new()
            .not_found(async |_| view! { <p>"no page"</p> })
            .api(Router::new().route("/api/x", get(async || "x")))
    };
    for path in ["/api", "/apis/x", "/other", "/x/api/y"] {
        let answer = ask(app(), "GET", path, &[], "").await;
        assert_eq!(answer.status, StatusCode::NOT_FOUND);
        assert!(answer.body.contains("no page"), "{path}: {}", answer.body);
    }
}

#[tokio::test]
async fn a_page_and_a_file_below_api_come_before_the_404() {
    let folder = std::env::temp_dir().join(format!("weave-api-{}", std::process::id()));
    std::fs::create_dir_all(folder.join("api")).unwrap();
    std::fs::write(folder.join("api/schema.txt"), "a file").unwrap();
    let app = || {
        App::new()
            .public_dir(&folder)
            .route("/api/docs", async |_| page())
            .api(Router::new().route("/api/x", get(async || "x")))
    };
    let answer = ask(app(), "GET", "/api/schema.txt", &[], "").await;
    assert_eq!(answer.body, "a file");
    let answer = ask(app(), "GET", "/api/docs", &[], "").await;
    assert!(answer.body.contains("a page"));
    ask(app(), "POST", "/api/schema.txt", &[], "")
        .await
        .error(404);
    std::fs::remove_dir_all(&folder).unwrap();
}

#[tokio::test]
async fn a_wrong_method_gives_405_as_json_with_the_allowed_ones() {
    let app = || {
        let router = Router::new().route("/api/x", get(async || "x").post(async || "x"));
        App::new().api(router)
    };
    for method in ["PUT", "DELETE", "OPTIONS", "PURGE"] {
        let answer = ask(app(), method, "/api/x", &[], "").await;
        assert_eq!(answer.error(405), "this path does not have this method");
        assert_eq!(text(&answer.headers, ALLOW), "GET,HEAD,POST");
    }
}

#[tokio::test]
async fn a_fallback_of_the_router_is_not_used() {
    let own = async || "the fallback of the router";
    let app = || {
        let nested = Router::new().route("/x", get(async || "x")).fallback(own);
        App::new()
            .api(Router::new().nest("/api/nested", nested).fallback(own))
            .api(
                Router::new()
                    .route("/api/y", get(async || "y"))
                    .fallback(own),
            )
    };
    for path in ["/api/nope", "/api/nested/nope"] {
        ask(app(), "GET", path, &[], "").await.error(404);
    }
    let answer = ask(app(), "GET", "/nope", &[], "").await;
    assert!(!answer.body.contains("the fallback"), "{}", answer.body);
    assert_eq!(ask(app(), "GET", "/api/nested/x", &[], "").await.body, "x");
    assert_eq!(ask(app(), "GET", "/api/y", &[], "").await.body, "y");
}

#[test]
#[should_panic(expected = "Overlapping method route")]
fn two_routes_with_one_path_and_method_are_an_error() {
    let router = || Router::new().route("/api/x", get(async || "x"));
    let _ = App::new().api(router()).merge(router()).into_router();
}

fn readers() -> Router {
    #[derive(Deserialize)]
    struct Field {
        a: String,
    }
    Router::new()
        .route(
            "/api/json",
            post(async |Json(text): Json<String>| text.len().to_string()),
        )
        .route(
            "/api/bytes",
            post(async |bytes: Bytes| bytes.len().to_string()),
        )
        .route(
            "/api/string",
            post(async |text: String| text.len().to_string()),
        )
        .route(
            "/api/form",
            post(async |Form(field): Form<Field>| field.a.len().to_string()),
        )
}

/// A body in pieces of 10 bytes, so no header says its size.
fn pieces(bytes: &str) -> Body {
    let pieces: Vec<Result<Bytes, std::io::Error>> = bytes
        .as_bytes()
        .chunks(10)
        .map(|piece| Ok(Bytes::copy_from_slice(piece)))
        .collect();
    Body::from_stream(futures_util::stream::iter(pieces))
}

#[tokio::test]
async fn a_body_over_the_limit_gives_413_as_json_for_each_extractor() {
    let long = |size: usize| {
        [
            (
                "/api/json",
                "application/json",
                format!("\"{}\"", "x".repeat(size - 2)),
            ),
            ("/api/bytes", "application/octet-stream", "x".repeat(size)),
            ("/api/string", "text/plain", "x".repeat(size)),
            (
                "/api/form",
                "application/x-www-form-urlencoded",
                format!("a={}", "x".repeat(size - 2)),
            ),
        ]
    };
    let app = || App::new().body_limit(100).api(readers());
    for (path, kind, body) in long(100) {
        for body in [Body::from(body.clone()), pieces(&body)] {
            let answer = ask(app(), "POST", path, &[("content-type", kind)], body).await;
            assert_eq!(answer.status, StatusCode::OK, "{path}: {}", answer.body);
        }
    }
    for (path, kind, body) in long(101) {
        for body in [Body::from(body.clone()), pieces(&body)] {
            let answer = ask(app(), "POST", path, &[("content-type", kind)], body).await;
            assert_eq!(answer.error(413), "the body is too large", "{path}");
        }
    }
}

#[tokio::test]
async fn the_limit_is_one_mebibyte_at_the_start() {
    let send = async |size: usize| {
        let app = App::new().api(readers());
        ask(app, "POST", "/api/bytes", &[], "x".repeat(size)).await
    };
    assert_eq!(send(1024 * 1024).await.status, StatusCode::OK);
    send(1024 * 1024 + 1).await.error(413);
}

#[tokio::test]
async fn one_route_can_have_another_limit() {
    let read = async |bytes: Bytes| bytes.len().to_string();
    let app = || {
        App::new().body_limit(10).api(
            Router::new()
                .route("/api/small", post(read))
                .route("/api/large", post(read).layer(DefaultBodyLimit::max(50))),
        )
    };
    let body = "x".repeat(50);
    let answer = ask(app(), "POST", "/api/large", &[], body.clone()).await;
    assert_eq!(answer.body, "50");
    ask(app(), "POST", "/api/small", &[], body).await.error(413);
    let answer = ask(app(), "POST", "/api/large", &[], "x".repeat(51)).await;
    answer.error(413);
    // The middleware is outside, so it does not lift the limit.
    let app = app().middleware(|router| router.layer(DefaultBodyLimit::disable()));
    let answer = ask(app, "POST", "/api/small", &[], "x".repeat(11)).await;
    answer.error(413);
}

#[tokio::test]
async fn a_handler_that_takes_the_raw_body_counts_itself() {
    let raw = async |body: Body| body.collect().await.unwrap().to_bytes().len().to_string();
    let app = App::new()
        .body_limit(10)
        .api(Router::new().route("/api/raw", post(raw)));
    let answer = ask(app, "POST", "/api/raw", &[], "x".repeat(50)).await;
    assert_eq!(answer.body, "50");
}

#[tokio::test]
async fn an_error_of_a_handler_or_an_extractor_stays_as_it_is() {
    let full = async || {
        let json = [(CONTENT_TYPE, "application/json")];
        (StatusCode::PAYLOAD_TOO_LARGE, json, r#"{"free":3}"#)
    };
    let tagged = async || {
        let headers = [
            ("x-kept", "yes"),
            // They describe the text that weave takes away.
            ("content-length", "4"),
            ("content-encoding", "identity"),
        ];
        (StatusCode::PAYLOAD_TOO_LARGE, headers, "full")
    };
    let app = || {
        App::new().api(
            readers()
                .route("/api/full", post(full))
                .route("/api/tagged", post(tagged))
                .route(
                    "/api/teapot",
                    get(async || (StatusCode::IM_A_TEAPOT, "tea")),
                )
                .route(
                    "/api/failed",
                    get(async || (StatusCode::BAD_GATEWAY, "later")),
                ),
        )
    };
    let answer = ask(app(), "POST", "/api/json", &[JSON], "7").await;
    assert_eq!(answer.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        text(&answer.headers, CONTENT_TYPE),
        "text/plain; charset=utf-8"
    );
    let answer = ask(app(), "POST", "/api/json", &[], "7").await;
    assert_eq!(answer.status, StatusCode::UNSUPPORTED_MEDIA_TYPE);
    let answer = ask(app(), "POST", "/api/full", &[], "").await;
    assert_eq!(answer.body, r#"{"free":3}"#);
    assert_eq!(ask(app(), "GET", "/api/teapot", &[], "").await.body, "tea");
    assert_eq!(
        ask(app(), "GET", "/api/failed", &[], "").await.body,
        "later"
    );
    // A text cannot be told from the one of an extractor. The headers stay.
    let answer = ask(app(), "POST", "/api/tagged", &[], "").await;
    answer.error(413);
    assert_eq!(text(&answer.headers, CONTENT_ENCODING), "");
    assert_eq!(
        text(&answer.headers, HeaderName::from_static("x-kept")),
        "yes"
    );
}

#[tokio::test(start_paused = true)]
async fn a_slow_handler_and_a_slow_body_give_500_as_json() {
    let slow = async || {
        tokio::time::sleep(LONG).await;
        "too late"
    };
    let app = || {
        App::new()
            .timeout(Duration::from_secs(5))
            .api(readers().route("/api/slow", get(slow)))
    };
    let start = tokio::time::Instant::now();
    let answer = ask(app(), "GET", "/api/slow", &[], "").await;
    assert_eq!(answer.error(500), "the handler did not finish in time");
    let never = Body::from_stream(futures_util::stream::pending::<Result<Bytes, axum::Error>>());
    let answer = ask(app(), "POST", "/api/bytes", &[], never).await;
    assert_eq!(answer.error(500), "the handler did not finish in time");
    assert_eq!(start.elapsed().as_secs(), 10);

    // Without a limit it ends.
    let answer = ask(app().timeout(None), "GET", "/api/slow", &[], "").await;
    assert_eq!(answer.body, "too late");
}

#[tokio::test(start_paused = true)]
async fn an_answer_that_began_has_no_time_limit() {
    let parts = futures_util::stream::unfold(0, async |number: u32| {
        tokio::time::sleep(Duration::from_secs(60)).await;
        (number < 3).then(|| (Ok::<_, axum::Error>(format!("{number};")), number + 1))
    });
    let body = Arc::new(std::sync::Mutex::new(Some(Body::from_stream(parts))));
    let router = Router::new().route(
        "/api/stream",
        get(move || {
            let body = body.lock().unwrap().take().unwrap();
            async { body }
        }),
    );
    let app = App::new().timeout(Duration::from_secs(5)).api(router);
    let answer = ask(app, "GET", "/api/stream", &[], "").await;
    assert_eq!(answer.body, "0;1;2;");
}

#[tokio::test]
async fn a_panic_gives_500_without_its_text() {
    async fn late() -> &'static str {
        tokio::task::yield_now().await;
        panic!("secret /srv/app/data.db")
    }
    #[allow(clippy::unused_async)]
    async fn index(Query(query): Query<std::collections::HashMap<String, String>>) -> String {
        query["missing"].clone()
    }
    let app = || {
        App::new().api(
            Router::new()
                .route("/api/late", get(late).delete(late))
                .route("/api/index", get(index)),
        )
    };
    for (method, path) in [
        ("GET", "/api/late"),
        ("DELETE", "/api/late"),
        ("GET", "/api/index"),
    ] {
        let answer = ask(app(), method, path, &[], "").await;
        assert_eq!(answer.error(500), "internal server error");
        for (name, value) in &answer.headers {
            let value = value.to_str().unwrap();
            assert!(
                !value.contains("secret") && !value.contains(".rs"),
                "{name}: {value}"
            );
        }
    }
}

#[tokio::test]
async fn a_route_can_set_its_own_cache_control() {
    let kept = async || ([(CACHE_CONTROL, "public, max-age=60")], "x");
    let app = || {
        let router = Router::new().route("/api/kept", get(kept)).route(
            "/api/x",
            get(async || "x").delete(async || StatusCode::NO_CONTENT),
        );
        App::new().api(router)
    };
    let answer = ask(app(), "GET", "/api/kept", &[], "").await;
    assert_eq!(text(&answer.headers, CACHE_CONTROL), "public, max-age=60");
    for method in ["GET", "DELETE"] {
        let answer = ask(app(), method, "/api/x", &[], "").await;
        assert_eq!(text(&answer.headers, CACHE_CONTROL), "no-store");
    }
}

#[tokio::test]
async fn the_routes_are_inside_the_middleware_the_security_headers_and_the_compression() {
    async fn mark(request: axum::extract::Request, next: Next) -> Response {
        let refuse = request.headers().contains_key("x-refuse");
        if refuse {
            return StatusCode::IM_A_TEAPOT.into_response();
        }
        let mut response = next.run(request).await;
        response
            .headers_mut()
            .insert("x-marked", "yes".parse().unwrap());
        response
    }
    let app = || {
        let router = Router::new().route("/api/x", get(async || "x".repeat(1000)));
        App::new()
            .api(router)
            .middleware(|router| router.layer(from_fn(mark)))
    };
    let answer = ask(app(), "GET", "/api/x", &[], "").await;
    let header = |name| text(&answer.headers, HeaderName::from_static(name)).to_owned();
    assert_eq!(header("x-marked"), "yes");
    assert_eq!(header("x-content-type-options"), "nosniff");
    let answer = ask(app(), "GET", "/api/x", &[("x-refuse", "1")], "").await;
    assert_eq!(answer.status, StatusCode::IM_A_TEAPOT);
    let (_, headers, _) = fetch(app(), "/api/x", &[("accept-encoding", "gzip")]).await;
    assert_eq!(text(&headers, CONTENT_ENCODING), "gzip");
}

// The fourth criterion: what does not change.

#[tokio::test(start_paused = true)]
async fn the_routes_of_merge_keep_no_rule_beside_api() {
    let slow = async |body: Bytes| {
        tokio::time::sleep(LONG).await;
        body.len().to_string()
    };
    let routes = Router::new()
        .route("/api/hook", post(slow))
        .route(
            "/api/large",
            post(async || (StatusCode::PAYLOAD_TOO_LARGE, "own")),
        )
        .route(
            "/api/state",
            get(async |state: Option<Extension<Prefix>>| state.is_some().to_string()),
        );
    let app = || {
        App::new()
            .state(Prefix("x"))
            .body_limit(10)
            .timeout(Duration::from_secs(1))
            .merge(routes.clone())
            .api(Router::new().route("/api/x", get(async || "x")))
    };
    let evil = [("origin", "https://evil.example")];
    let answer = ask(app(), "POST", "/api/hook", &evil, "x".repeat(50)).await;
    assert_eq!(answer.body, "50");
    assert_eq!(text(&answer.headers, CACHE_CONTROL), "");
    let answer = ask(app(), "POST", "/api/large", &evil, "").await;
    assert_eq!(answer.body, "own");
    assert_eq!(ask(app(), "GET", "/api/state", &[], "").await.body, "false");
    let answer = ask(app(), "PUT", "/api/hook", &[], "").await;
    assert_eq!(answer.status, StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(answer.body, "", "the 405 of axum");
}

/// Status, headers and body of an answer, as one text.
async fn whole(app: App, method: Method, path: &str) -> String {
    let answer = ask(app, method.as_str(), path, &[], "").await;
    format!("{} {:?}\n{}", answer.status, answer.headers, answer.body)
}

#[tokio::test]
async fn an_app_without_api_answers_below_api_with_its_404_page() {
    let app = || {
        App::new()
            .state(Prefix("x"))
            .merge(Router::new().route("/api/x", get(async || "x")))
            .not_found(async |_| view! { <p>"no page"</p> })
    };
    for method in [Method::GET, Method::POST, Method::HEAD] {
        let below = whole(app(), method.clone(), "/api/nope").await;
        assert_eq!(below, whole(app(), method.clone(), "/nope").await);
        assert!(below.starts_with("404") && below.contains("text/html"));
        assert_eq!(below.contains("no page"), method != Method::HEAD);
    }
}

#[tokio::test]
async fn the_pages_of_an_app_are_the_same_with_and_without_api() {
    let api = || Router::new().route("/api/x", delete(async || "x"));
    for path in ["/", "/counter", "/missing"] {
        let without = whole(hello::app(), Method::GET, path).await;
        assert_eq!(
            without,
            whole(hello::app().api(api()), Method::GET, path).await
        );
    }
}
