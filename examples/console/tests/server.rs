//! What the server of the example sends, without a browser. These are the
//! checks that a copy of the example must keep: who can read and write what.

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{HeaderMap, Method, Request, StatusCode, header};
use futures_util::StreamExt as _;
use tower::ServiceExt as _;
use weave::{App, Sessions, SigningKey};

const KEY: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

fn app() -> App {
    let key = SigningKey::from_base64(KEY).expect("a key");
    console::server::server(Sessions::new(key))
}

fn router() -> Router {
    app().into_router()
}

struct Answer {
    status: StatusCode,
    headers: HeaderMap,
    text: String,
}

impl Answer {
    fn header(&self, name: header::HeaderName) -> &str {
        self.headers
            .get(name)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
    }

    /// `name=value` of the cookie that the answer sets.
    fn cookie(&self) -> String {
        let cookie = self.header(header::SET_COOKIE);
        cookie.split(';').next().unwrap_or_default().to_owned()
    }
}

async fn send(router: &Router, method: Method, path: &str, cookie: &str, form: &str) -> Answer {
    let mut request = Request::builder().method(method).uri(path);
    if !cookie.is_empty() {
        request = request.header(header::COOKIE, cookie);
    }
    // A browser names the type of a form also when the form is empty.
    let posted = request.method_ref() == Some(&Method::POST);
    if posted {
        request = request.header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
    }
    let request = request
        .body(Body::from(form.to_owned()))
        .expect("a request");
    let response = router.clone().oneshot(request).await.expect("an answer");
    let (parts, body) = response.into_parts();
    let bytes = to_bytes(body, 1 << 20).await.expect("a body");
    Answer {
        status: parts.status,
        headers: parts.headers,
        text: String::from_utf8(bytes.to_vec()).expect("text"),
    }
}

async fn get(router: &Router, path: &str, cookie: &str) -> Answer {
    send(router, Method::GET, path, cookie, "").await
}

async fn post(router: &Router, path: &str, cookie: &str, form: &str) -> Answer {
    send(router, Method::POST, path, cookie, form).await
}

async fn sign_in(router: &Router, user: &str) -> String {
    let form = format!("user={user}&password=demo");
    let answer = post(router, "/login", "", &form).await;
    assert_eq!(answer.status, StatusCode::SEE_OTHER);
    assert_eq!(answer.header(header::LOCATION), "/");
    answer.cookie()
}

/// The value of `name` on the `<main>` of the page.
fn of_main<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let main = &text[text.find("<main")?..];
    let tag = &main[..main.find('>')?];
    let value = &tag[tag.find(&format!(" {name}=\""))? + name.len() + 3..];
    value.split('"').next()
}

#[tokio::test]
async fn each_page_of_the_console_sends_a_visitor_to_the_sign_in_page() {
    let router = router();
    for path in ["/", "/reports", "/settings"] {
        let answer = get(&router, path, "").await;
        assert_eq!(answer.status, StatusCode::SEE_OTHER, "{path}");
        assert_eq!(answer.header(header::LOCATION), "/login", "{path}");
        let forged = get(&router, path, "__Host-session=forged").await;
        assert_eq!(forged.header(header::LOCATION), "/login", "{path}");
    }
}

#[tokio::test]
async fn the_action_of_the_settings_checks_the_session() {
    let router = router();
    let answer = post(&router, "/settings", "", "user=ada&note=from+nobody").await;
    assert_eq!(answer.status, StatusCode::SEE_OTHER);
    assert_eq!(answer.header(header::LOCATION), "/login");
    for user in ["ada", "ben"] {
        let cookie = sign_in(&router, user).await;
        let page = get(&router, "/settings", &cookie).await;
        assert!(!page.text.contains("from nobody"), "{user}");
    }
}

#[tokio::test]
async fn each_user_reads_their_own_note() {
    let router = router();
    let ada = sign_in(&router, "ada").await;
    let saved = post(&router, "/settings", &ada, "user=ada&note=%3Cb%3Ecakes").await;
    assert_eq!(saved.status, StatusCode::SEE_OTHER);
    assert_eq!(saved.header(header::LOCATION), "/settings");
    let page = get(&router, "/settings", &ada).await;
    assert!(page.text.contains("&lt;b&gt;cakes"), "{}", page.text);
    assert!(!page.text.contains("<b>cakes"));
    let ben = sign_in(&router, "ben").await;
    let page = get(&router, "/settings", &ben).await;
    assert!(!page.text.contains("cakes"), "{}", page.text);
}

#[tokio::test]
async fn an_empty_or_long_note_is_refused() {
    let router = router();
    let ada = sign_in(&router, "ada").await;
    let long = format!("user=ada&note={}", "x".repeat(201));
    for form in ["user=ada&note=+++", long.as_str()] {
        let answer = post(&router, "/settings", &ada, form).await;
        assert_eq!(answer.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(answer.text.contains("aria-invalid=\"true\""));
        assert_eq!(of_main(&answer.text, "data-weave-shell"), Some("console"));
    }
}

#[tokio::test]
async fn a_wrong_sign_in_starts_no_session() {
    let router = router();
    for form in [
        "user=ada&password=wrong",
        "user=nobody&password=demo",
        "user=&password=",
        "",
    ] {
        let answer = post(&router, "/login", "", form).await;
        assert_eq!(answer.status, StatusCode::UNPROCESSABLE_ENTITY, "{form}");
        assert_eq!(answer.header(header::SET_COOKIE), "", "{form}");
        assert_eq!(of_main(&answer.text, "data-weave-shell"), Some("login"));
    }
}

#[tokio::test]
async fn the_session_cookie_is_for_https_and_not_for_scripts() {
    let router = router();
    let answer = post(&router, "/login", "", "user=ada&password=demo").await;
    let cookie = answer.header(header::SET_COOKIE);
    assert!(cookie.starts_with("__Host-session="), "{cookie}");
    for part in ["HttpOnly", "Secure", "SameSite=Lax"] {
        assert!(cookie.contains(part), "{part}: {cookie}");
    }
}

#[tokio::test]
async fn a_post_from_another_site_is_refused() {
    let router = router();
    let request = Request::post("/login")
        .header(header::ORIGIN, "https://elsewhere.example")
        .header("sec-fetch-site", "cross-site")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(Body::from("user=ada&password=demo"))
        .expect("a request");
    let answer = router.oneshot(request).await.expect("an answer");
    assert_eq!(answer.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn signing_out_ends_the_cookie() {
    let router = router();
    let ada = sign_in(&router, "ada").await;
    let answer = post(&router, "/login", &ada, "sign-out=yes").await;
    assert_eq!(answer.status, StatusCode::SEE_OTHER);
    assert_eq!(answer.header(header::LOCATION), "/login");
    assert_eq!(answer.cookie(), "__Host-session=");
    assert!(answer.header(header::SET_COOKIE).contains("Max-Age=0"));
}

#[tokio::test]
async fn the_sign_in_page_is_not_for_who_is_signed_in() {
    let router = router();
    let ada = sign_in(&router, "ada").await;
    let answer = get(&router, "/login", &ada).await;
    assert_eq!(answer.status, StatusCode::SEE_OTHER);
    assert_eq!(answer.header(header::LOCATION), "/");
}

#[tokio::test]
async fn the_pages_of_the_console_share_one_frame() {
    let router = router();
    let ada = sign_in(&router, "ada").await;
    let mut frames = Vec::new();
    for path in ["/", "/reports", "/settings"] {
        let page = get(&router, path, &ada).await;
        assert_eq!(page.status, StatusCode::OK, "{path}");
        assert_eq!(page.header(header::CACHE_CONTROL), "no-store", "{path}");
        assert_eq!(of_main(&page.text, "data-weave-shell"), Some("console"));
        // Without a frame, a click to the page loads it as a whole.
        let frame = of_main(&page.text, "data-weave-frame");
        frames.push(frame.expect("a frame").to_owned());
    }
    assert_eq!(frames[0], frames[1]);
    assert_eq!(frames[0], frames[2]);
    let login = get(&router, "/login", "").await;
    assert_eq!(of_main(&login.text, "data-weave-shell"), Some("login"));
    assert_ne!(of_main(&login.text, "data-weave-frame"), Some(&*frames[0]));
}

#[tokio::test]
async fn the_page_for_an_unknown_path_shows_the_shell_only_to_who_is_signed_in() {
    let router = router();
    let unknown = get(&router, "/nothing", "").await;
    assert_eq!(unknown.status, StatusCode::NOT_FOUND);
    assert_eq!(unknown.text.matches("<main").count(), 1, "{}", unknown.text);
    assert!(!unknown.text.contains("<nav"), "{}", unknown.text);
    assert_eq!(of_main(&unknown.text, "data-weave-shell"), None);
    assert!(!unknown.text.contains("Sign out"));
    let ada = sign_in(&router, "ada").await;
    let unknown = get(&router, "/nothing", &ada).await;
    assert_eq!(unknown.status, StatusCode::NOT_FOUND);
    assert_eq!(of_main(&unknown.text, "data-weave-shell"), Some("console"));
    assert!(!unknown.text.contains("aria-current=\"page\""));
}

#[tokio::test]
async fn the_menu_marks_the_page_that_is_shown() {
    let router = router();
    let ada = sign_in(&router, "ada").await;
    for (path, name) in [("/", "Overview"), ("/reports", "Reports")] {
        let page = get(&router, path, &ada).await;
        assert_eq!(page.text.matches("aria-current=\"page\"").count(), 1);
        let marked = &page.text[page.text.find("aria-current=\"page\"").expect("a mark")..];
        assert!(
            marked.starts_with(&format!("aria-current=\"page\">{name}<")),
            "{marked:.60}"
        );
    }
}

#[tokio::test]
async fn the_feed_needs_a_session_and_is_of_that_user() {
    let router = router();
    let nobody = get(&router, "/feed", "").await;
    assert_eq!(nobody.status, StatusCode::UNAUTHORIZED);
    for user in ["ada", "ben"] {
        let cookie = sign_in(&router, user).await;
        let request = Request::get(format!("/feed?user={user}"))
            .header(header::COOKIE, cookie)
            .body(Body::empty())
            .expect("a request");
        let response = router.clone().oneshot(request).await.expect("an answer");
        assert_eq!(response.status(), StatusCode::OK);
        let mut body = response.into_body().into_data_stream();
        let first = body.next().await.expect("an event").expect("bytes");
        let first = String::from_utf8(first.to_vec()).expect("text");
        assert_eq!(first, format!("data: {user}: update 1\n\n"));
    }
}

#[tokio::test]
async fn below_a_base_path_each_link_and_redirect_has_the_prefix() {
    let router = app().base_path_nested("/team").into_router();
    let visitor = get(&router, "/team/reports", "").await;
    assert_eq!(visitor.header(header::LOCATION), "/team/login");
    let answer = post(&router, "/team/login", "", "user=ada&password=demo").await;
    assert_eq!(answer.header(header::LOCATION), "/team/");
    let ada = answer.cookie();
    let home = get(&router, "/team/", &ada).await;
    assert_eq!(home.status, StatusCode::OK);
    for address in ["/team/", "/team/reports", "/team/settings"] {
        let link = format!("href=\"{address}\"");
        assert!(home.text.contains(&link), "{address}: {}", home.text);
    }
    assert!(home.text.contains("action=\"/team/login\""));
    let login = get(&router, "/team/login", "").await;
    assert_eq!(of_main(&login.text, "data-weave-shell"), Some("login"));
}

#[tokio::test]
async fn the_browser_does_not_keep_the_sign_in_page() {
    // Back after a sign-out must not bring the typed name and password.
    let router = router();
    let page = get(&router, "/login", "").await;
    assert_eq!(page.header(header::CACHE_CONTROL), "no-store");
}

#[tokio::test]
async fn a_form_that_another_user_was_shown_changes_nothing() {
    // A tab of ada stays open while ben signs in to the same browser. Without
    // a redirect, the answer would go into the shell that names ada.
    let router = router();
    let ben = sign_in(&router, "ben").await;
    for form in ["user=ada&note=plums", "user=ada&note=", "note=plums"] {
        let answer = post(&router, "/settings", &ben, form).await;
        assert_eq!(answer.status, StatusCode::SEE_OTHER, "{form}");
        assert_eq!(answer.header(header::LOCATION), "/settings", "{form}");
    }
    let page = get(&router, "/settings", &ben).await;
    assert!(!page.text.contains("plums"), "{}", page.text);
}

#[tokio::test]
async fn the_feed_is_only_for_the_user_of_the_page() {
    // An event stream connects again by itself, with the cookie of then.
    let router = router();
    let ben = sign_in(&router, "ben").await;
    for path in ["/feed?user=ada", "/feed"] {
        // Only the status: a stream that is let through has no end.
        let request = Request::get(path)
            .header(header::COOKIE, ben.as_str())
            .body(Body::empty())
            .expect("a request");
        let answer = router.clone().oneshot(request).await.expect("an answer");
        assert_eq!(answer.status(), StatusCode::FORBIDDEN, "{path}");
    }
}
