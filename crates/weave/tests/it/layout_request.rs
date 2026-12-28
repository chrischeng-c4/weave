//! Tests for layouts that take `&PageRequest` (ADR 0040, issue 239).

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use axum::body::Body;
use axum::http::header::{CACHE_CONTROL, COOKIE, SET_COOKIE};
use axum::http::{Method, Request, StatusCode};
use axum::response::IntoResponse as _;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tower::ServiceExt as _;
use weave::{
    App, Head, HeadProps, IntoLayout, PageRequest, PageResult, Sessions, SigningKey, StaticSite,
    Suspense, SuspenseProps, View, view,
};

use super::static_export::Temp;
use super::{FORM, fetch, get_from, post, send, text};

const SESSION_KEY: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

#[derive(Serialize, Deserialize)]
struct User {
    name: String,
}

fn sessions() -> Sessions {
    let key = SigningKey::from_base64(SESSION_KEY).expect("valid key");
    Sessions::new(key).not_secure()
}

fn session_cookie(user: &str) -> String {
    let cookie = sessions()
        .start(&User {
            name: user.to_owned(),
        })
        .expect("signed cookie");
    let response = (cookie, ()).into_response();
    let header = response
        .headers()
        .get(SET_COOKIE)
        .expect("set-cookie")
        .to_str()
        .expect("text");
    header.split(';').next().expect("name=value").to_owned()
}

fn of_main<'a>(html: &'a str, attr: &str) -> Option<&'a str> {
    let main = &html[html.find("<main")?..];
    let tag = &main[..main.find('>')?];
    let marker = format!(" {attr}=\"");
    let value = &tag[tag.find(&marker)? + marker.len()..];
    value.split('"').next()
}

const MENU: [(&str, &str); 3] = [
    ("/", "Overview"),
    ("/reports", "Reports"),
    ("/settings", "Settings"),
];

fn menu_layout(page: View, request: &PageRequest) -> View {
    let links: Vec<View> = MENU
        .iter()
        .map(|&(path, label)| {
            let href = request.href(path);
            let current = if request.path() == path {
                "page"
            } else {
                "false"
            };
            view! { <li><a href=href aria-current=current>{label}</a></li> }
        })
        .collect();
    let seen = request.path().to_owned();
    let query = request.query("q").unwrap_or_default().to_owned();
    let user = request
        .session::<User>()
        .map(|user| user.name)
        .unwrap_or_default();
    view! {
        <html lang="en">
            <head><meta charset="utf-8"/><title>"Console"</title></head>
            <body>
                <header data-layout-path=seen data-layout-query=query data-layout-user=user>
                    <nav><ul>{links}</ul></nav>
                </header>
                <main data-weave-shell="console">{page}</main>
            </body>
        </html>
    }
}

#[tokio::test]
async fn existing_layout_and_untyped_closure_and_empty_page_keep_working() {
    fn plain_layout(page: View) -> View {
        view! { <div class="plain">{page}</div> }
    }
    fn outer_plain(page: View) -> View {
        view! { <div class="outer">{page}</div> }
    }
    fn inner_plain(page: View) -> View {
        view! { <div class="inner">{page}</div> }
    }
    let app = App::new()
        .layout(plain_layout)
        .route("/", |_: PageRequest| async {
            view! { <p>"home"</p> }
        })
        .page(
            "/bare",
            |_: PageRequest| async {
                view! { <p>"bare"</p> }
            },
            &[],
        )
        .page(
            "/nested",
            |_: PageRequest| async {
                view! { <p>"nested"</p> }
            },
            &[outer_plain, inner_plain],
        );
    let (status, body) = get_from(app, "/").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body,
        "<!DOCTYPE html><div class=\"plain\"><p>home</p></div>"
    );

    let nested_app = App::new().page(
        "/nested",
        |_: PageRequest| async {
            view! { <p>"nested"</p> }
        },
        &[outer_plain, inner_plain],
    );
    let (status, body) = get_from(nested_app, "/nested").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body,
        "<!DOCTYPE html><div class=\"outer\"><div class=\"inner\"><p>nested</p></div></div>"
    );

    let closure_app = App::new()
        .layout(|page| view! { <div class="closure">{page}</div> })
        .route("/", |_: PageRequest| async {
            view! { <p>"ok"</p> }
        });
    let (status, body) = get_from(closure_app, "/").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body,
        "<!DOCTYPE html><div class=\"closure\"><p>ok</p></div>"
    );
}

#[tokio::test]
async fn layout_with_request_renders_menu_aria_current_and_base_path() {
    async fn page(request: PageRequest) -> View {
        let path = request.path().to_owned();
        view! { <p data-page-path=path>"content"</p> }
    }
    let build = |nested: bool| {
        let app = App::new()
            .layout_with(menu_layout)
            .route("/", page)
            .route("/reports", page)
            .route("/settings", page);
        if nested {
            app.base_path_nested("/team")
        } else {
            app.base_path("/team")
        }
    };

    for (nested, req_prefix) in [(false, ""), (true, "/team")] {
        for (route_path, label) in MENU {
            let req_path = format!("{req_prefix}{route_path}");
            let (status, body) = get_from(build(nested), &req_path).await;
            assert_eq!(status, StatusCode::OK, "nested={nested} path={req_path}");
            assert!(
                body.contains(&format!("data-layout-path=\"{route_path}\"")),
                "layout path mismatch: {body}"
            );
            assert!(
                body.contains(&format!("data-page-path=\"{route_path}\"")),
                "page path mismatch: {body}"
            );
            for (link_path, _) in MENU {
                let expected_href = format!("href=\"/team{link_path}\"");
                assert!(body.contains(&expected_href), "{expected_href}: {body}");
            }
            assert_eq!(body.matches("aria-current=\"page\"").count(), 1, "{body}");
            let active = format!("href=\"/team{route_path}\" aria-current=\"page\">{label}</a>");
            assert!(body.contains(&active), "missing {active} in {body}");
        }
    }
}

#[tokio::test]
async fn nested_layouts_mix_both_forms_and_share_the_same_request() {
    #[derive(Clone)]
    struct Label(&'static str);
    #[derive(Clone)]
    struct Ext(&'static str);

    fn outer(page: View, request: &PageRequest) -> View {
        let info = format!(
            "{}:{}",
            request.path(),
            request.query("q").unwrap_or_default()
        );
        let param = request.param("slug").unwrap_or_default().to_owned();
        let state = request.state::<Label>().map_or("", |l| l.0).to_owned();
        let ext = request.extension::<Ext>().map_or("", |e| e.0).to_owned();
        view! {
            <html>
                <head><title>"Outer"</title></head>
                <body>
                    <Head><meta name="outer" content="yes"/></Head>
                    <div
                        id="outer"
                        data-req=info
                        data-hdr=request.header("x-mark").unwrap_or("").to_owned()
                        data-param=param
                        data-state=state
                        data-ext=ext
                    >
                        {page}
                    </div>
                </body>
            </html>
        }
    }
    fn middle(page: View) -> View {
        view! {
            <Head><meta name="middle" content="yes"/><title>"Middle"</title></Head>
            <div id="middle">{page}</div>
        }
    }
    fn inner(page: View, request: &PageRequest) -> View {
        let info = format!(
            "{}:{}",
            request.path(),
            request.query("q").unwrap_or_default()
        );
        let param = request.param("slug").unwrap_or_default().to_owned();
        let state = request.state::<Label>().map_or("", |l| l.0).to_owned();
        let ext = request.extension::<Ext>().map_or("", |e| e.0).to_owned();
        view! {
            <Head><title>"Inner"</title></Head>
            <div
                id="inner"
                data-req=info
                data-hdr=request.header("x-mark").unwrap_or("").to_owned()
                data-param=param
                data-state=state
                data-ext=ext
            >
                {page}
            </div>
        }
    }
    async fn page(request: PageRequest) -> View {
        let path = request.path().to_owned();
        view! {
            <Head><title>"Page"</title></Head>
            <p id="page" data-path=path>"body"</p>
        }
    }

    let layouts = [
        outer.into_layout(),
        middle.into_layout(),
        inner.into_layout(),
    ];
    let app = App::new()
        .base_path_nested("/sub")
        .state(Label("app-state"))
        .middleware(|router| {
            router.layer(axum::middleware::from_fn(
                |mut request: axum::extract::Request, next: axum::middleware::Next| async move {
                    request.extensions_mut().insert(Ext("req-ext"));
                    next.run(request).await
                },
            ))
        })
        .page_with("/docs/{slug}", page, &layouts);
    let (status, _, body) = fetch(app, "/sub/docs/intro?q=abc", &[("x-mark", "42")]).await;
    let body = String::from_utf8(body).expect("UTF-8");
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("<title>Page</title>"), "{body}");
    assert!(
        body.contains("<meta name=\"outer\" content=\"yes\">"),
        "{body}"
    );
    assert!(
        body.contains("<meta name=\"middle\" content=\"yes\">"),
        "{body}"
    );
    let outer_pos = body.find("id=\"outer\"").expect("outer");
    let middle_pos = body.find("id=\"middle\"").expect("middle");
    let inner_pos = body.find("id=\"inner\"").expect("inner");
    let page_pos = body.find("id=\"page\"").expect("page");
    assert!(outer_pos < middle_pos && middle_pos < inner_pos && inner_pos < page_pos);
    assert!(body.contains(
        "id=\"outer\" data-req=\"/docs/intro:abc\" data-hdr=\"42\" data-param=\"intro\" data-state=\"app-state\" data-ext=\"req-ext\""
    ), "{body}");
    assert!(body.contains(
        "id=\"inner\" data-req=\"/docs/intro:abc\" data-hdr=\"42\" data-param=\"intro\" data-state=\"app-state\" data-ext=\"req-ext\""
    ), "{body}");
    assert!(body.contains("id=\"page\" data-path=\"/docs/intro\""));
}

#[tokio::test]
async fn not_found_and_error_pages_pass_the_failed_request_to_root_layout() {
    async fn missing(_: PageRequest) -> View {
        view! { <h1>"Not found"</h1> }
    }
    async fn error_page(_: PageRequest) -> View {
        view! { <h1>"Error"</h1> }
    }
    async fn returns_not_found(_: PageRequest) -> PageResult {
        PageResult::NotFound
    }
    async fn returns_error(_: PageRequest) -> PageResult {
        PageResult::Error("secret".to_owned())
    }
    async fn panics(_: PageRequest) -> View {
        panic!("secret panic");
    }

    let app = || {
        App::new()
            .base_path_nested("/team")
            .layout_with(menu_layout)
            .route("/gone", returns_not_found)
            .route("/fail", returns_error)
            .route("/panic", panics)
            .route("/reports", returns_not_found)
            .route("/settings", returns_error)
            .not_found(missing)
            .error(error_page)
    };

    for (path, expected_status, expected_req_path, expected_current) in [
        (
            "/team/missing?q=why",
            StatusCode::NOT_FOUND,
            "/missing",
            None,
        ),
        ("/team/gone?q=why", StatusCode::NOT_FOUND, "/gone", None),
        (
            "/team/fail?q=why",
            StatusCode::INTERNAL_SERVER_ERROR,
            "/fail",
            None,
        ),
        (
            "/team/panic?q=why",
            StatusCode::INTERNAL_SERVER_ERROR,
            "/panic",
            None,
        ),
        (
            "/team/reports?q=why",
            StatusCode::NOT_FOUND,
            "/reports",
            Some("href=\"/team/reports\" aria-current=\"page\">Reports</a>"),
        ),
        (
            "/team/settings?q=why",
            StatusCode::INTERNAL_SERVER_ERROR,
            "/settings",
            Some("href=\"/team/settings\" aria-current=\"page\">Settings</a>"),
        ),
    ] {
        let (status, body) = get_from(app(), path).await;
        assert_eq!(status, expected_status, "{path}");
        assert!(
            body.contains(&format!("data-layout-path=\"{expected_req_path}\"")),
            "{path}: {body}"
        );
        assert!(
            body.contains("data-layout-query=\"why\""),
            "query missing on {path}: {body}"
        );
        match expected_current {
            Some(link) => {
                assert_eq!(body.matches("aria-current=\"page\"").count(), 1, "{body}");
                assert!(body.contains(link), "missing {link} in {body}");
            }
            None => assert!(
                !body.contains("aria-current=\"page\""),
                "no menu link should be current on {path}: {body}"
            ),
        }
        assert!(body.contains("href=\"/team/reports\""), "{path}: {body}");
    }
}

#[tokio::test]
async fn action_layout_gets_post_request_without_newly_set_session() {
    fn layout(page: View, request: &PageRequest) -> View {
        let seen_user = request
            .session::<User>()
            .map(|user| user.name)
            .unwrap_or_else(|| "none".to_owned());
        let seen_note = request.form("note").unwrap_or("none").to_owned();
        let seen_path = request.path().to_owned();
        view! {
            <html>
                <head><title>"Action"</title></head>
                <body data-user=seen_user data-note=seen_note data-path=seen_path>
                    <nav><a href=request.href("/settings") aria-current=if request.path() == "/settings" { "page" } else { "false" }>"Settings"</a></nav>
                    <main>{page}</main>
                </body>
            </html>
        }
    }
    async fn page(_: PageRequest) -> View {
        view! { <form method="post"></form> }
    }
    async fn action(request: PageRequest) -> PageResult {
        let cookie = request
            .start_session(&User {
                name: "ben".to_owned(),
            })
            .expect("session cookie");
        PageResult::from(view! { <p>"saved"</p> })
            .status(422)
            .cookie(cookie)
    }
    let app = || {
        App::new()
            .base_path_nested("/team")
            .sessions(sessions())
            .layout_with(layout)
            .route("/settings", page)
            .action("/settings", action)
    };

    // Signed out before the post: the layout still sees "none", even though
    // the response sets a session cookie for "ben".
    let (status, headers, body) = post(app(), "/team/settings", &[FORM], "note=hello").await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(text(&headers, SET_COOKIE).starts_with("session="));
    assert!(body.contains("data-user=\"none\""), "{body}");
    assert!(body.contains("data-note=\"hello\""), "{body}");
    assert!(body.contains("data-path=\"/settings\""), "{body}");
    assert!(body.contains("href=\"/team/settings\" aria-current=\"page\""));

    // Signed in as "ada" before the post: the layout sees "ada", not "ben".
    let ada = session_cookie("ada");
    let (status, headers, body) = post(
        app(),
        "/team/settings",
        &[FORM, (COOKIE.as_str(), &ada)],
        "note=updated",
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(text(&headers, SET_COOKIE).starts_with("session="));
    assert!(body.contains("data-user=\"ada\""), "{body}");
    assert!(body.contains("data-note=\"updated\""), "{body}");
}

#[tokio::test]
async fn static_site_export_passes_export_request_without_cookies() {
    fn layout(page: View, request: &PageRequest) -> View {
        let user = request
            .session::<User>()
            .map(|u| u.name)
            .unwrap_or_else(|| "none".to_owned());
        let cookie = request.cookie("theme").unwrap_or_else(|| "none".to_owned());
        let links: Vec<View> = [("/", "Home"), ("/about", "About")]
            .into_iter()
            .map(|(path, label)| {
                let current = if request.path() == path {
                    "page"
                } else {
                    "false"
                };
                view! { <a href=request.href(path) aria-current=current>{label}</a> }
            })
            .collect();
        view! {
            <html>
                <head><title>"Static"</title></head>
                <body data-path=request.path().to_owned() data-user=user data-cookie=cookie>
                    <nav>{links}</nav>
                    <main>{page}</main>
                </body>
            </html>
        }
    }
    async fn page(_: PageRequest) -> View {
        view! { <h1>"Page"</h1> }
    }
    let dir = Temp::new("layout-request-export");
    let public = dir.join("public");
    let out = dir.join("out");
    fs::create_dir(&public).expect("public dir");

    App::new()
        .base_path("/site")
        .public_dir(&public)
        .sessions(sessions())
        .layout_with(layout)
        .route("/", page)
        .route("/about", page)
        .not_found(page)
        .static_site(StaticSite::new())
        .export(&out)
        .await
        .expect("export succeeds");

    let index = fs::read_to_string(out.join("index.html")).expect("index.html");
    assert!(index.contains("data-path=\"/\""), "{index}");
    assert!(index.contains("data-user=\"none\""), "{index}");
    assert!(index.contains("data-cookie=\"none\""), "{index}");
    assert!(index.contains("href=\"/site/\" aria-current=\"page\">Home</a>"));

    let about = fs::read_to_string(out.join("about/index.html")).expect("about/index.html");
    assert!(about.contains("data-path=\"/about\""), "{about}");
    assert!(about.contains("href=\"/site/about\" aria-current=\"page\">About</a>"));

    let not_found = fs::read_to_string(out.join("404.html")).expect("404.html");
    assert!(not_found.contains("data-user=\"none\""), "{not_found}");
    assert!(!not_found.contains("aria-current=\"page\""), "{not_found}");
}

#[tokio::test]
async fn streamed_page_runs_layout_before_first_byte() {
    let open = Arc::new(watch::Sender::new(false));
    let gate = Arc::clone(&open);
    let app = App::new()
        .base_path("/team")
        .layout_with(menu_layout)
        .route("/reports", move |_: PageRequest| {
            let gate = Arc::clone(&gate);
            async move {
                let slow = async move {
                    let mut rx = gate.subscribe();
                    rx.wait_for(|ready| *ready).await.expect("gate");
                    view! { <p id="late">"done"</p> }
                };
                view! {
                    <h1>"Reports"</h1>
                    <Suspense fallback={view! { <p id="fallback">"loading"</p> }} content={slow}/>
                }
            }
        });
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    tokio::spawn(async move {
        axum::serve(listener, app.into_router())
            .await
            .expect("serve");
    });

    let mut stream = TcpStream::connect(addr).await.expect("connect");
    stream
        .write_all(b"GET /reports HTTP/1.1\r\nhost: localhost\r\nconnection: close\r\n\r\n")
        .await
        .expect("write");

    let mut first = Vec::new();
    let mut buf = [0u8; 4096];
    let head_and_start = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let n = stream.read(&mut buf).await.expect("read");
            assert!(n > 0, "connection closed early");
            first.extend_from_slice(&buf[..n]);
            let text = String::from_utf8_lossy(&first);
            if text.contains("id=\"fallback\"") {
                break text.into_owned();
            }
        }
    })
    .await
    .expect("first chunk arrived before gate opened");

    assert!(head_and_start.contains("href=\"/team/reports\" aria-current=\"page\">Reports</a>"));
    assert!(!head_and_start.contains("id=\"late\""));

    open.send_replace(true);
    let mut rest = Vec::new();
    stream.read_to_end(&mut rest).await.expect("read rest");
    let rest = String::from_utf8_lossy(&rest);
    assert!(rest.contains("id=\"late\""), "{rest}");
}

#[tokio::test]
async fn soft_navigation_shell_and_session_caching() {
    async fn page(_: PageRequest) -> View {
        view! { <p>"plain page does not read session"</p> }
    }
    let app = || {
        App::new()
            .sessions(sessions())
            .layout_with(menu_layout)
            .route("/", page)
            .route("/reports", page)
    };
    let ada = session_cookie("ada");
    let ben = session_cookie("ben");

    let (status, headers_home, home_bytes) = fetch(app(), "/", &[(COOKIE.as_str(), &ada)]).await;
    let home = String::from_utf8(home_bytes).expect("UTF-8");
    assert_eq!(status, StatusCode::OK);
    // Caching: no-store even though only the layout read the session.
    assert_eq!(text(&headers_home, CACHE_CONTROL), "no-store");
    assert!(home.contains("data-layout-user=\"ada\""), "{home}");
    assert_eq!(of_main(&home, "data-weave-shell"), Some("console"));
    let frame_home = of_main(&home, "data-weave-frame")
        .expect("frame on home")
        .to_owned();

    let (_, _, reports_bytes) = fetch(app(), "/reports", &[(COOKIE.as_str(), &ada)]).await;
    let reports = String::from_utf8(reports_bytes).expect("UTF-8");
    let frame_reports = of_main(&reports, "data-weave-frame")
        .expect("frame on reports")
        .to_owned();
    assert_eq!(frame_home, frame_reports);
    assert!(reports.contains("href=\"/reports\" aria-current=\"page\">Reports</a>"));

    let (_, _, ben_bytes) = fetch(app(), "/", &[(COOKIE.as_str(), &ben)]).await;
    let ben_home = String::from_utf8(ben_bytes).expect("UTF-8");
    let frame_ben = of_main(&ben_home, "data-weave-frame")
        .expect("frame on ben")
        .to_owned();
    assert_ne!(frame_home, frame_ben);
}

#[tokio::test]
async fn layout_with_request_panic_matches_existing_layout_panic() {
    fn panicking(_page: View, _request: &PageRequest) -> View {
        panic!("layout with request boom");
    }
    let router_root = App::new()
        .layout_with(panicking)
        .route("/", |_: PageRequest| async {
            view! { <p>"ok"</p> }
        })
        .into_router();
    let req = Request::builder()
        .method(Method::GET)
        .uri("/")
        .body(Body::empty())
        .unwrap();
    let err = tokio::spawn(async move { router_root.oneshot(req).await })
        .await
        .expect_err("root layout panic unwinds request");
    assert!(err.is_panic(), "{err}");

    let router_page = App::new()
        .page_with(
            "/",
            |_: PageRequest| async {
                view! { <p>"ok"</p> }
            },
            &[panicking.into_layout()],
        )
        .into_router();
    let req = Request::builder()
        .method(Method::GET)
        .uri("/")
        .body(Body::empty())
        .unwrap();
    let err = tokio::spawn(async move { router_page.oneshot(req).await })
        .await
        .expect_err("page layout panic unwinds request");
    assert!(err.is_panic(), "{err}");

    let router_404 = App::new()
        .layout_with(panicking)
        .not_found(|_: PageRequest| async {
            view! { <p>"404"</p> }
        })
        .into_router();
    let req = Request::builder()
        .method(Method::GET)
        .uri("/missing")
        .body(Body::empty())
        .unwrap();
    let err = tokio::spawn(async move { router_404.oneshot(req).await })
        .await
        .expect_err("404 layout panic unwinds request");
    assert!(err.is_panic(), "{err}");

    let router_error = App::new()
        .layout_with(panicking)
        .route("/fail", |_: PageRequest| async {
            PageResult::Error("boom".to_owned())
        })
        .error(|_: PageRequest| async {
            view! { <p>"500"</p> }
        })
        .into_router();
    let req = Request::builder()
        .method(Method::GET)
        .uri("/fail")
        .body(Body::empty())
        .unwrap();
    let err = tokio::spawn(async move { router_error.oneshot(req).await })
        .await
        .expect_err("error layout panic unwinds request");
    assert!(err.is_panic(), "{err}");

    // Confirm a non-panicking request still works identically.
    let (status, _, _) = send(
        App::new()
            .layout_with(menu_layout)
            .route("/", |_: PageRequest| async {
                view! { <p>"ok"</p> }
            }),
        "/",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn layout_with_accepts_a_prebuilt_layout() {
    let layout: weave::Layout = menu_layout.into_layout();
    let app = App::new()
        .layout_with(layout)
        .route("/", |_: PageRequest| async {
            view! { <p>"ok"</p> }
        });
    let (status, body) = get_from(app, "/").await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("data-layout-path=\"/\""), "{body}");
    assert!(
        body.contains("aria-current=\"page\">Overview</a>"),
        "{body}"
    );
}

pub(super) struct GeneratedApp(PathBuf);

impl GeneratedApp {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "weave-generated-layout-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");
        Self(dir)
    }

    fn write(&self, rel: &str, content: &str) {
        let path = self.0.join(rel);
        fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
        fs::write(path, content).expect("write");
    }

    fn root(&self) -> &Path {
        &self.0
    }
}

impl Drop for GeneratedApp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Generates a real app with `weave-build` containing both layout forms (nested),
/// a page, an action, `_404`, and `_error`, and verifies it compiles with trybuild.
pub(super) fn check_generated_app_compiles(cases: &trybuild::TestCases) -> GeneratedApp {
    let app = GeneratedApp::new();
    app.write(
        "src/routes/_layout.rs",
        "use weave::{PageRequest, View, view};\n\
         pub fn layout(page: View, request: &PageRequest) -> View {\n\
             let path = request.path().to_owned();\n\
             view! { <html><body data-path=path>{page}</body></html> }\n\
         }\n",
    );
    app.write(
        "src/routes/docs/_layout.rs",
        "use weave::{View, view};\n\
         pub fn layout(page: View) -> View {\n\
             view! { <section class=\"docs\">{page}</section> }\n\
         }\n",
    );
    app.write(
        "src/routes/index.rs",
        "use weave::{PageRequest, PageResult, View, view};\n\
         pub async fn page(_request: PageRequest) -> View { view! { <p>\"home\"</p> } }\n\
         pub async fn action(_request: PageRequest) -> PageResult { PageResult::Redirect(\"/\".to_owned()) }\n",
    );
    app.write(
        "src/routes/docs/index.rs",
        "use weave::{PageRequest, View, view};\n\
         pub async fn page(_request: PageRequest) -> View { view! { <p>\"docs\"</p> } }\n",
    );
    app.write(
        "src/routes/_404.rs",
        "use weave::{PageRequest, View, view};\n\
         pub async fn page(_request: PageRequest) -> View { view! { <p>\"404\"</p> } }\n",
    );
    app.write(
        "src/routes/_error.rs",
        "use weave::{PageRequest, View, view};\n\
         pub async fn page(_request: PageRequest) -> View { view! { <p>\"500\"</p> } }\n",
    );

    let generated = weave_build::generate_to_string(app.root(), "generated_layout_test")
        .expect("weave-build generates code");
    assert!(generated.contains(".layout_with("), "{generated}");
    assert!(generated.contains(".page_with("), "{generated}");
    let main = format!("{generated}\nfn main() {{ let _ = app(); }}\n");
    app.write("generated_main.rs", &main);
    cases.pass(app.root().join("generated_main.rs"));
    app
}
