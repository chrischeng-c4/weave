//! Sessions over HTTP (ADR 0020): who reads them, and what a cache may keep.

use std::path::PathBuf;
use std::sync::OnceLock;

use axum::body::Body;
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE, COOKIE, LOCATION, SET_COOKIE};
use axum::http::{HeaderMap, Method, Request, StatusCode};
use axum::routing::get;
use http_body_util::BodyExt;
use serde::{Deserialize, Serialize};
use tower::ServiceExt;
use weave::{
    App, Cookie, PageRequest, PageResult, ServerFnError, ServerFnRoute, Sessions, SigningKey,
    Suspense, SuspenseProps, View, view,
};

const KEY: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

#[derive(Serialize, Deserialize)]
struct Login {
    user: String,
}

fn sessions() -> Sessions {
    Sessions::new(SigningKey::from_base64(KEY).expect("a key"))
}

fn who(request: &PageRequest) -> String {
    request
        .session::<Login>()
        .map_or_else(|| "out".to_owned(), |login| login.user)
}

async fn home(request: PageRequest) -> View {
    let user = who(&request);
    view! { <p>"user=" {user}</p> }
}

async fn sign_in(request: PageRequest) -> Result<PageResult, weave::SessionError> {
    let login = Login {
        user: request.form("user").unwrap_or("ada").to_owned(),
    };
    Ok(PageResult::Redirect("/".to_owned()).cookie(request.start_session(&login)?))
}

async fn sign_out(request: PageRequest) -> PageResult {
    PageResult::Redirect("/".to_owned()).cookie(request.end_session())
}

/// A GET that starts a session, so a request without the cookie gets one.
async fn set(request: PageRequest) -> Result<PageResult, weave::SessionError> {
    let cookie = request.start_session(&Login {
        user: "ada".to_owned(),
    })?;
    Ok(PageResult::from(view! { <p>"set"</p> }).cookie(cookie))
}

async fn set_and_missing(request: PageRequest) -> PageResult {
    PageResult::NotFound.cookie(request.end_session())
}

async fn set_and_fail(request: PageRequest) -> PageResult {
    // A redirect that also sets `location` becomes the error page.
    PageResult::Redirect("/".to_owned())
        .header("location", "/x")
        .cookie(request.end_session())
}

async fn own_cache(_request: PageRequest) -> PageResult {
    PageResult::from(view! { <p>"own"</p> }).header("cache-control", "public, max-age=60")
}

async fn own_missing(_request: PageRequest) -> PageResult {
    PageResult::NotFound.header("cache-control", "private, max-age=5")
}

async fn go(_request: PageRequest) -> PageResult {
    PageResult::Redirect("/".to_owned())
}

async fn moved(_request: PageRequest) -> PageResult {
    PageResult::Redirect("/".to_owned()).permanent()
}

async fn missing(_request: PageRequest) -> PageResult {
    PageResult::NotFound
}

async fn fail(_request: PageRequest) -> PageResult {
    PageResult::Error("broken".to_owned())
}

async fn late() -> View {
    tokio::task::yield_now().await;
    view! { <p>"late"</p> }
}

async fn stream(_request: PageRequest) -> View {
    view! { <Suspense fallback="Loading" content={late()}/> }
}

async fn theme(request: PageRequest) -> View {
    let theme = request.signed_cookie("theme").unwrap_or_default();
    view! { <p>"theme=" {theme}</p> }
}

async fn set_theme(request: PageRequest) -> Result<PageResult, weave::SessionError> {
    let cookie = request.sign(Cookie::new("theme", "dark"))?;
    Ok(PageResult::Redirect("/theme".to_owned()).cookie(cookie))
}

async fn error_page(_request: PageRequest) -> View {
    view! { <p>"error page"</p> }
}

async fn not_found_page(_request: PageRequest) -> View {
    view! { <p>"not found page"</p> }
}

async fn who_fn(request: PageRequest, _args: serde_json::Value) -> Result<String, ServerFnError> {
    Ok(who(&request))
}

/// A folder with a static file and a file of the browser package. It is
/// written one time, so the `etag` of a file stays.
fn files() -> PathBuf {
    static FOLDER: OnceLock<PathBuf> = OnceLock::new();
    FOLDER
        .get_or_init(|| {
            let folder =
                std::env::temp_dir().join(format!("weave-sessions-{}", std::process::id()));
            std::fs::create_dir_all(&folder).expect("a folder");
            std::fs::write(folder.join("style.css"), "body {}").expect("a file");
            std::fs::write(folder.join("app.js"), "//").expect("a file");
            folder
        })
        .clone()
}

fn plain() -> App {
    let shared = sessions();
    let read = shared.clone();
    let layered = shared.clone();
    let api = axum::Router::new().route(
        "/api/who",
        get(move |headers: HeaderMap| {
            let read = read.clone();
            async move {
                read.read::<Login>(&headers)
                    .map_or_else(|| "out".to_owned(), |login| login.user)
            }
        }),
    );
    App::new()
        .route("/", home)
        .action("/", sign_out)
        .route("/in", home)
        .action("/in", sign_in)
        .route("/set", set)
        .route("/set-missing", set_and_missing)
        .route("/set-fail", set_and_fail)
        .route("/own", own_cache)
        .route("/own-missing", own_missing)
        .route("/go", go)
        .route("/moved", moved)
        .route("/missing", missing)
        .route("/style.css", missing)
        .route("/fail", fail)
        .route("/stream", stream)
        .route("/theme", theme)
        .action("/theme", set_theme)
        .server_fn(ServerFnRoute::new("/_weave/fn/who", who_fn))
        .merge(api)
        .middleware(move |router| {
            router.layer(axum::middleware::map_request(
                move |mut request: axum::extract::Request| {
                    let user = layered
                        .read::<Login>(request.headers())
                        .map(|login| login.user);
                    async move {
                        if let Some(user) = user {
                            let value = user.parse().expect("a header value");
                            request.headers_mut().insert("x-user", value);
                        }
                        request
                    }
                },
            ))
        })
        .route("/seen", |request: PageRequest| async move {
            let user = request.header("x-user").unwrap_or("out").to_owned();
            view! { <p>"seen=" {user}</p> }
        })
        .public_dir(files())
        .package_dir(files())
}

fn app() -> App {
    plain().sessions(sessions())
}

struct Answer {
    status: StatusCode,
    headers: HeaderMap,
    body: String,
}

impl Answer {
    fn cache(&self) -> Option<&str> {
        let mut values = self.headers.get_all(CACHE_CONTROL).iter();
        let first = values.next().map(|value| value.to_str().expect("text"));
        assert!(values.next().is_none(), "one cache-control");
        first
    }

    fn cookie(&self) -> &str {
        self.headers
            .get(SET_COOKIE)
            .map_or("", |value| value.to_str().expect("text"))
    }
}

async fn ask(app: App, method: Method, path: &str, cookie: &str, body: &str) -> Answer {
    let mut request = Request::builder().method(method).uri(path);
    if !cookie.is_empty() {
        request = request.header(COOKIE, cookie);
    }
    if !body.is_empty() {
        let kind = if body.starts_with('{') {
            "application/json"
        } else {
            "application/x-www-form-urlencoded"
        };
        request = request.header(CONTENT_TYPE, kind);
    }
    let request = request
        .body(Body::from(body.to_owned()))
        .expect("a request");
    let response = app
        .into_router()
        .oneshot(request)
        .await
        .expect("a response");
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("a body")
        .to_bytes();
    Answer {
        status,
        headers,
        body: String::from_utf8_lossy(&bytes).into_owned(),
    }
}

async fn visit(path: &str, cookie: &str) -> Answer {
    ask(app(), Method::GET, path, cookie, "").await
}

/// The cookie that a sign-in gives, as the browser sends it back.
async fn signed_in() -> String {
    let answer = ask(app(), Method::POST, "/in", "", "user=ada").await;
    assert_eq!(answer.status, StatusCode::SEE_OTHER);
    assert_eq!(answer.headers[LOCATION], "/");
    let cookie = answer.cookie();
    assert!(cookie.starts_with("__Host-session=v1."), "{cookie}");
    cookie.split(';').next().expect("a pair").to_owned()
}

#[tokio::test]
async fn a_session_is_read_by_pages_server_functions_routes_and_middleware() {
    let cookie = signed_in().await;
    assert!(visit("/", &cookie).await.body.contains("user=ada"));
    assert!(visit("/seen", &cookie).await.body.contains("seen=ada"));
    assert_eq!(visit("/api/who", &cookie).await.body, "ada");
    let call = ask(app(), Method::POST, "/_weave/fn/who", &cookie, "{}").await;
    assert_eq!(call.body, "\"ada\"");
    assert_eq!(visit("/api/who", "").await.body, "out");
    let bad = format!("{cookie}x");
    assert_eq!(visit("/api/who", &bad).await.body, "out");
}

#[tokio::test]
async fn signing_out_removes_the_cookie() {
    let cookie = signed_in().await;
    let answer = ask(app(), Method::POST, "/", &cookie, "a=1").await;
    assert_eq!(answer.status, StatusCode::SEE_OTHER);
    assert!(
        answer
            .cookie()
            .starts_with("__Host-session=; Path=/; Max-Age=0")
    );
    assert_eq!(answer.cache(), Some("no-store"));
}

#[tokio::test]
async fn every_page_for_a_session_is_not_kept() {
    let cookie = signed_in().await;
    for path in [
        "/", "/go", "/moved", "/missing", "/nothing", "/fail", "/stream", "/theme",
    ] {
        let answer = visit(path, &cookie).await;
        assert_eq!(answer.cache(), Some("no-store"), "{path}");
        // Without the cookie, weave adds nothing.
        assert_eq!(visit(path, "").await.cache(), None, "{path}");
        let other = visit(path, "a=1; __Host-session2=x; session=y").await;
        assert_eq!(other.cache(), None, "{path}");
    }
    assert!(visit("/stream", &cookie).await.body.contains("late"));
    // A cookie that is not valid still counts: the browser has something.
    assert_eq!(
        visit("/", "__Host-session=junk").await.cache(),
        Some("no-store")
    );
    let head = ask(app(), Method::HEAD, "/", &cookie, "").await;
    assert_eq!(head.cache(), Some("no-store"));
}

#[tokio::test]
async fn the_error_page_and_the_404_page_of_the_app_are_not_kept() {
    let cookie = signed_in().await;
    let custom = || app().error(error_page).not_found(not_found_page);
    for (path, status, text) in [
        ("/fail", StatusCode::INTERNAL_SERVER_ERROR, "error page"),
        ("/nothing", StatusCode::NOT_FOUND, "not found page"),
        ("/missing", StatusCode::NOT_FOUND, "not found page"),
    ] {
        let answer = ask(custom(), Method::GET, path, &cookie, "").await;
        assert_eq!(answer.status, status);
        assert!(answer.body.contains(text));
        assert_eq!(answer.cache(), Some("no-store"), "{path}");
    }
}

#[tokio::test]
async fn a_response_that_sets_the_session_is_not_kept() {
    for path in ["/set", "/set-missing", "/set-fail"] {
        let answer = visit(path, "").await;
        if path != "/set-fail" {
            assert!(answer.cookie().starts_with("__Host-session="), "{path}");
        }
        let expected = (path != "/set-fail").then_some("no-store");
        assert_eq!(answer.cache(), expected, "{path}");
    }
    let custom = app().not_found(own_cache);
    let answer = ask(custom, Method::GET, "/set-missing", "", "").await;
    assert_eq!(
        answer.cache(),
        Some("no-store"),
        "the 404 page cannot undo it"
    );
}

#[tokio::test]
async fn a_cookie_with_a_longer_name_is_not_the_session() {
    async fn other(_request: PageRequest) -> PageResult {
        PageResult::from(view! { <p>"other"</p> }).cookie(Cookie::new("__Host-session2", "1"))
    }
    let app = app().route("/other", other);
    let answer = ask(app, Method::GET, "/other", "", "").await;
    assert!(answer.cookie().starts_with("__Host-session2=1"));
    assert_eq!(answer.cache(), None);
}

#[tokio::test]
async fn a_page_with_its_own_cache_control_keeps_it() {
    let cookie = signed_in().await;
    assert_eq!(
        visit("/own", &cookie).await.cache(),
        Some("public, max-age=60")
    );
    let answer = visit("/own-missing", &cookie).await;
    assert_eq!(answer.cache(), Some("private, max-age=5"));
    let custom = app().not_found(own_cache);
    let answer = ask(custom, Method::GET, "/nothing", &cookie, "").await;
    assert_eq!(answer.cache(), Some("public, max-age=60"));
}

#[tokio::test]
async fn files_keep_their_headers() {
    let cookie = signed_in().await;
    for path in ["/style.css", "/_weave/app.js"] {
        let with = visit(path, &cookie).await;
        let without = visit(path, "").await;
        assert_eq!(with.status, StatusCode::OK, "{path}");
        assert_eq!(with.headers, without.headers, "{path}");
        assert_eq!(with.cache(), None, "{path}");
    }
}

#[tokio::test]
async fn a_signed_cookie_goes_there_and_back() {
    let answer = ask(app(), Method::POST, "/theme", "", "a=1").await;
    let cookie = answer
        .cookie()
        .split(';')
        .next()
        .expect("a pair")
        .to_owned();
    assert!(cookie.starts_with("theme=v1."), "{cookie}");
    let page = visit("/theme", &cookie).await;
    assert!(page.body.contains("theme=dark"));
    assert_eq!(page.cache(), Some("no-store"));
    assert!(!visit("/theme", "theme=dark").await.body.contains("dark"));
}

/// A signed cookie of the app, as the browser sends it back.
async fn themed() -> String {
    let answer = ask(app(), Method::POST, "/theme", "", "a=1").await;
    answer
        .cookie()
        .split(';')
        .next()
        .expect("a pair")
        .to_owned()
}

#[tokio::test]
async fn every_page_for_a_signed_cookie_is_not_kept() {
    let cookie = themed().await;
    for path in [
        "/", "/theme", "/go", "/moved", "/missing", "/nothing", "/fail", "/stream",
    ] {
        let answer = visit(path, &format!("a=1; {cookie}")).await;
        assert_eq!(answer.cache(), Some("no-store"), "{path}");
    }
    assert_eq!(
        visit("/own", &cookie).await.cache(),
        Some("public, max-age=60")
    );
    for path in ["/style.css", "/_weave/app.js"] {
        assert_eq!(visit(path, &cookie).await.cache(), None, "{path}");
    }
}

#[tokio::test]
async fn a_cookie_that_is_not_signed_changes_nothing() {
    for value in [
        "", "v", "v1", "v1.", "v1.x", "v1..", "v1.12", "v1.1x.a", "v1.x.1.", "v2.1.a.b", "xv1.1.a",
        "1.1.a.b",
    ] {
        let answer = visit("/", &format!("plain={value}; {value}; =")).await;
        assert_eq!(answer.cache(), None, "{value:?}");
    }
}

/// Pages that set a cookie, for the cache rules of the answer.
fn setting() -> App {
    async fn signed(request: &PageRequest) -> Cookie {
        request.sign(Cookie::new("theme", "dark")).expect("a key")
    }
    app()
        .route("/sign-view", |request: PageRequest| async move {
            let cookie = signed(&request).await;
            PageResult::from(view! { <p>"set"</p> }).cookie(cookie)
        })
        .route("/sign-go", |request: PageRequest| async move {
            let cookie = signed(&request).await;
            PageResult::Redirect("/".to_owned()).cookie(cookie)
        })
        .route("/sign-missing", |request: PageRequest| async move {
            let cookie = signed(&request).await;
            PageResult::NotFound.cookie(cookie)
        })
        .route("/sign-own", |request: PageRequest| async move {
            let cookie = signed(&request).await;
            PageResult::from(view! { <p>"own"</p> })
                .cookie(cookie)
                .header("cache-control", "public, max-age=60")
        })
        .route("/plain-set", |_request: PageRequest| async move {
            PageResult::from(view! { <p>"plain"</p> }).cookie(Cookie::new("theme", "v1.x"))
        })
}

#[tokio::test]
async fn a_response_that_sets_a_signed_cookie_is_not_kept() {
    for (path, cache) in [
        ("/sign-view", Some("no-store")),
        ("/sign-go", Some("no-store")),
        ("/sign-missing", Some("no-store")),
        ("/sign-own", Some("public, max-age=60")),
        ("/plain-set", None),
    ] {
        let answer = ask(setting(), Method::GET, path, "", "").await;
        assert!(answer.cookie().starts_with("theme="), "{path}");
        assert_eq!(answer.cache(), cache, "{path}");
    }
}

#[tokio::test]
async fn an_app_without_sessions_keeps_its_headers() {
    let cookie = themed().await;
    for path in ["/", "/theme", "/missing", "/go"] {
        let answer = ask(plain(), Method::GET, path, &cookie, "").await;
        assert_eq!(answer.cache(), None, "{path}");
    }
}

#[tokio::test]
async fn an_app_without_sessions_reads_none() {
    let cookie = signed_in().await;
    let page = ask(plain(), Method::GET, "/", &cookie, "").await;
    assert!(page.body.contains("user=out"));
    assert_eq!(page.cache(), None);
    let start = ask(plain(), Method::POST, "/in", "", "user=ada").await;
    assert_eq!(start.status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(start.cookie(), "");
    let sign = ask(plain(), Method::POST, "/theme", "", "a=1").await;
    assert_eq!(sign.status, StatusCode::INTERNAL_SERVER_ERROR);
    let theme = ask(plain(), Method::GET, "/theme", "theme=v1.1.a.b", "").await;
    assert_eq!(theme.status, StatusCode::OK);
    let end = ask(plain(), Method::POST, "/", "", "a=1").await;
    assert!(end.cookie().starts_with("__Host-session=; "));
}

#[tokio::test]
async fn sessions_work_below_a_base_path() {
    let cookie = signed_in().await;
    let external = app().base_path("/app");
    let page = ask(external, Method::GET, "/", &cookie, "").await;
    assert!(page.body.contains("ada"));
    assert_eq!(page.cache(), Some("no-store"));

    let nested = || app().base_path_nested("/app");
    let start = ask(nested(), Method::POST, "/app/in", "", "user=ada").await;
    assert_eq!(start.headers[LOCATION], "/app/");
    assert!(start.cookie().contains("; Path=/;"), "{}", start.cookie());
    for path in ["/app/", "/app/nothing"] {
        let answer = ask(nested(), Method::GET, path, &cookie, "").await;
        assert_eq!(answer.cache(), Some("no-store"), "{path}");
    }
    let who = ask(nested(), Method::GET, "/app/api/who", &cookie, "").await;
    assert_eq!(who.body, "ada");
}
