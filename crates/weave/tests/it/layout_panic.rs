//! Panic recovery for layouts and islands outside `<Suspense>` (issue 273).

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use axum::body::Body;
use axum::http::header::{CACHE_CONTROL, CONTENT_SECURITY_POLICY, SET_COOKIE};
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt as _;
use serde::{Deserialize, Serialize};
use tokio::sync::watch;
use tower::ServiceExt as _;
use weave::{
    App, Cookie, Csp, IntoLayout, PageRequest, PageResult, Security, Sessions, SigningKey,
    StaticSite, Suspense, SuspenseProps, View, asset, island, shared_signal, signal, view,
};

use super::static_export::Temp;
use super::{FORM, guide_style_hash, post, send};

weave::styles!(panic_style, "css/late.css");
weave::styles!(clean_style, "css/other.css");

const SECRET_LAYOUT: &str = "secret-layout-panic-273";
const SECRET_ISLAND: &str = "secret-island-panic-273";
const SECRET_ISLAND_RENDER: &str = "secret-island-render-panic-273";
const SECRET_DYNAMIC: &str = "secret-dynamic-panic-273";
const SESSION_KEY: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const PUBLIC_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/guide/public");

#[derive(Serialize, Deserialize)]
struct User {
    name: String,
}

fn sessions() -> Sessions {
    let key = SigningKey::from_base64(SESSION_KEY).expect("valid key");
    Sessions::new(key).not_secure()
}

fn shell(page: View) -> View {
    view! { <html><head><title>"App"</title></head><body><main data-weave-shell="app">{page}</main></body></html> }
}

fn panicking_layout(_page: View) -> View {
    panic!("{SECRET_LAYOUT}");
}

fn panicking_layout_with_request(_page: View, _request: &PageRequest) -> View {
    panic!("{SECRET_LAYOUT}");
}

#[island]
fn BoomIsland() -> View {
    panic!("{SECRET_ISLAND}");
}

#[island]
fn BoomDuringRenderIsland() -> View {
    let (count, set_count) = signal(1_i32);
    set_count.set(2);
    let (_, set_shared) = shared_signal("leak-key", || "clean".to_owned());
    set_shared.set("secret-leaked-shared".to_owned());
    let boom = View::Dynamic(Box::new(|| panic!("{SECRET_ISLAND_RENDER}")));
    view! { <div class=panic_style::late>{count.get()}{boom}</div> }
}

#[island]
fn CleanIsland() -> View {
    let (count, set_count) = signal(7_i32);
    set_count.set(count.get() + 1);
    let (shared, _) = shared_signal("leak-key", || "clean".to_owned());
    view! { <span class=clean_style::other data-shared=shared.get()>{count.get()}</span> }
}

async fn custom_error(_: PageRequest) -> View {
    view! { <h1>"Custom error page"</h1> }
}

async fn custom_not_found(_: PageRequest) -> View {
    view! { <h1>"Custom 404 page"</h1> }
}

fn panicking_dynamic() -> View {
    View::Dynamic(Box::new(|| panic!("{SECRET_DYNAMIC}")))
}

async fn head(app: App, path: &str) -> (StatusCode, axum::http::HeaderMap, String) {
    let request = Request::head(path).body(Body::empty()).expect("request");
    let response = app
        .into_router()
        .oneshot(request)
        .await
        .expect("router response");
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("body")
        .to_bytes();
    let body = String::from_utf8(bytes.to_vec()).expect("utf-8");
    (status, headers, body)
}

#[tokio::test]
async fn page_layout_and_island_panics_give_error_page_without_headers_or_cookies() {
    let app = || {
        App::new()
            .sessions(sessions())
            .security(Security::new().csp(Csp::new()))
            .layout(shell)
            .page_with(
                "/layout",
                |request: PageRequest| async move {
                    let session = request
                        .start_session(&User {
                            name: "ada".to_owned(),
                        })
                        .expect("session cookie");
                    PageResult::from(view! { <p>"ok"</p> })
                        .status(201)
                        .header("x-page-mark", "leak")
                        .header("content-security-policy", "default-src 'none'")
                        .cookie(Cookie::new("leaked", "yes"))
                        .cookie(session)
                },
                &[panicking_layout.into_layout()],
            )
            .page_with(
                "/layout-req",
                |_: PageRequest| async {
                    view! { <p>"ok"</p> }
                },
                &[panicking_layout_with_request.into_layout()],
            )
            .route("/island", |_: PageRequest| async {
                PageResult::from(view! { <BoomIsland/> })
                    .status(201)
                    .header("x-page-mark", "leak")
                    .header("content-security-policy", "default-src 'none'")
                    .cookie(Cookie::new("leaked", "yes"))
            })
            .route("/island-render", |_: PageRequest| async {
                PageResult::from(view! { <BoomDuringRenderIsland/> })
                    .header("x-page-mark", "leak")
                    .cookie(Cookie::new("leaked", "yes"))
            })
            .route("/dynamic", |_: PageRequest| async {
                PageResult::from(panicking_dynamic())
                    .header("x-page-mark", "leak")
                    .cookie(Cookie::new("leaked", "yes"))
            })
            .error(custom_error)
    };

    for (path, secret) in [
        ("/layout", SECRET_LAYOUT),
        ("/layout-req", SECRET_LAYOUT),
        ("/island", SECRET_ISLAND),
        ("/island-render", SECRET_ISLAND_RENDER),
        ("/dynamic", SECRET_DYNAMIC),
    ] {
        let (status, headers, body) = send(app(), path).await;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR, "{path}");
        assert!(body.contains("Custom error page"), "{path}: {body}");
        assert!(!body.contains(secret), "{path}: {body}");
        assert!(!headers.contains_key("x-page-mark"), "{path}: {headers:?}");
        assert!(!headers.contains_key(SET_COOKIE), "{path}: {headers:?}");
        let csp = headers
            .get(CONTENT_SECURITY_POLICY)
            .expect("weave CSP")
            .to_str()
            .expect("text");
        assert_ne!(csp, "default-src 'none'", "{path}: {csp}");
        if path == "/layout" {
            // The dropped page CSP and session change must not strip the frame
            // from the error page.
            assert!(body.contains("data-weave-frame=\""), "{body}");
        }
    }
}

#[tokio::test]
async fn action_layout_and_island_panics_give_error_page_and_keep_saved_state() {
    let saved = Arc::new(AtomicUsize::new(0));
    let app = |saved: Arc<AtomicUsize>| {
        let saved_layout = Arc::clone(&saved);
        let saved_island = Arc::clone(&saved);
        App::new()
            .layout(shell)
            .page_with(
                "/layout",
                |_: PageRequest| async {
                    view! { <form method="post"></form> }
                },
                &[panicking_layout.into_layout()],
            )
            .action("/layout", move |_: PageRequest| {
                let saved = Arc::clone(&saved_layout);
                async move {
                    saved.fetch_add(1, Ordering::SeqCst);
                    PageResult::from(view! { <p>"saved"</p> })
                        .status(422)
                        .header("x-action-mark", "leak")
                        .cookie(Cookie::new("action_cookie", "yes"))
                }
            })
            .route("/island", |_: PageRequest| async {
                view! { <form method="post"></form> }
            })
            .action("/island", move |_: PageRequest| {
                let saved = Arc::clone(&saved_island);
                async move {
                    saved.fetch_add(1, Ordering::SeqCst);
                    PageResult::from(view! { <BoomIsland/> })
                        .status(422)
                        .header("x-action-mark", "leak")
                        .cookie(Cookie::new("action_cookie", "yes"))
                }
            })
            .error(custom_error)
    };

    for (path, expected_saved, secret) in
        [("/layout", 1, SECRET_LAYOUT), ("/island", 2, SECRET_ISLAND)]
    {
        let (status, headers, body) = post(app(Arc::clone(&saved)), path, &[FORM], "a=1").await;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR, "{path}");
        assert!(body.contains("Custom error page"), "{path}: {body}");
        assert!(!body.contains(secret), "{path}: {body}");
        assert!(
            !headers.contains_key("x-action-mark"),
            "{path}: {headers:?}"
        );
        assert!(!headers.contains_key(SET_COOKIE), "{path}: {headers:?}");
        assert_eq!(saved.load(Ordering::SeqCst), expected_saved, "{path}");
    }
}

#[tokio::test]
async fn not_found_layout_and_island_panics_give_builtin_404() {
    let layout_app = || {
        App::new()
            .layout(panicking_layout)
            .route("/gone", |_: PageRequest| async { PageResult::NotFound })
            .not_found(custom_not_found)
    };
    for path in ["/missing", "/gone"] {
        let (status, _, body) = send(layout_app(), path).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
        assert!(body.contains("<h1>404 Not found</h1>"), "{path}: {body}");
        assert!(!body.contains(SECRET_LAYOUT), "{path}: {body}");
    }

    let island_app = || {
        App::new()
            .layout(shell)
            .route("/gone", |_: PageRequest| async { PageResult::NotFound })
            .not_found(|_: PageRequest| async {
                PageResult::from(view! { <BoomIsland/> })
                    .header("x-404-mark", "leak")
                    .cookie(Cookie::new("leaked_404", "yes"))
            })
    };
    for path in ["/missing", "/gone"] {
        let (status, headers, body) = send(island_app(), path).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
        assert!(body.contains("<h1>404 Not found</h1>"), "{path}: {body}");
        assert!(!body.contains(SECRET_ISLAND), "{path}: {body}");
        assert!(!headers.contains_key("x-404-mark"), "{path}: {headers:?}");
        assert!(!headers.contains_key(SET_COOKIE), "{path}: {headers:?}");
    }
}

#[tokio::test]
async fn error_page_layout_and_island_panics_give_builtin_500_without_retry() {
    fn counting_panicking_layout(_page: View, request: &PageRequest) -> View {
        let calls = request.state::<Arc<AtomicUsize>>().expect("counter state");
        let n = calls.fetch_add(1, Ordering::SeqCst);
        assert!(n < 4, "error layout retried in a loop: {n}");
        panic!("{SECRET_LAYOUT}");
    }
    let error_calls = Arc::new(AtomicUsize::new(0));
    let layout_calls = Arc::new(AtomicUsize::new(0));
    let app = App::new()
        .state(Arc::clone(&layout_calls))
        .layout_with(counting_panicking_layout)
        .route("/", |_: PageRequest| async {
            view! { <p>"ok"</p> }
        })
        .error({
            let error_calls = Arc::clone(&error_calls);
            move |_: PageRequest| {
                let error_calls = Arc::clone(&error_calls);
                async move {
                    error_calls.fetch_add(1, Ordering::SeqCst);
                    view! { <h1>"Custom error"</h1> }
                }
            }
        });
    let (status, _, body) = send(app, "/").await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert!(
        body.contains("<h1>500 Internal server error</h1>"),
        "{body}"
    );
    assert!(!body.contains(SECRET_LAYOUT), "{body}");
    assert_eq!(error_calls.load(Ordering::SeqCst), 1);
    assert_eq!(layout_calls.load(Ordering::SeqCst), 2);

    let island_error_calls = Arc::new(AtomicUsize::new(0));
    let app = App::new()
        .layout(shell)
        .route("/fail", |_: PageRequest| async {
            PageResult::Error("boom".to_owned())
        })
        .error({
            let island_error_calls = Arc::clone(&island_error_calls);
            move |_: PageRequest| {
                let island_error_calls = Arc::clone(&island_error_calls);
                async move {
                    island_error_calls.fetch_add(1, Ordering::SeqCst);
                    PageResult::from(view! { <BoomIsland/> })
                        .header("x-err-mark", "leak")
                        .cookie(Cookie::new("leaked_err", "yes"))
                }
            }
        });
    let (status, headers, body) = send(app, "/fail").await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert!(
        body.contains("<h1>500 Internal server error</h1>"),
        "{body}"
    );
    assert!(!body.contains(SECRET_ISLAND), "{body}");
    assert!(!headers.contains_key("x-err-mark"), "{headers:?}");
    assert!(!headers.contains_key(SET_COOKIE), "{headers:?}");
    assert_eq!(island_error_calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn base_path_handles_layout_and_island_panics() {
    for nested in [false, true] {
        let build = || {
            let app = App::new()
                .layout(shell)
                .page_with(
                    "/layout",
                    |_: PageRequest| async {
                        view! { <p>"ok"</p> }
                    },
                    &[panicking_layout.into_layout()],
                )
                .route("/island", |_: PageRequest| async {
                    view! { <BoomIsland/> }
                })
                .error(custom_error);
            if nested {
                app.base_path_nested("/team")
            } else {
                app.base_path("/team")
            }
        };
        let prefix = if nested { "/team" } else { "" };
        for (path, secret) in [
            (format!("{prefix}/layout"), SECRET_LAYOUT),
            (format!("{prefix}/island"), SECRET_ISLAND),
        ] {
            let (status, _, body) = send(build(), &path).await;
            assert_eq!(
                status,
                StatusCode::INTERNAL_SERVER_ERROR,
                "nested={nested} {path}"
            );
            assert!(body.contains("Custom error page"), "{body}");
            assert!(!body.contains(secret), "{body}");
        }
    }
}

#[tokio::test]
async fn streamed_page_catches_panics_before_first_byte_and_keeps_late_part_rule() {
    struct OnDrop(Arc<AtomicUsize>);
    impl Drop for OnDrop {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }
    let started = Arc::new(AtomicUsize::new(0));
    let dropped = Arc::new(AtomicUsize::new(0));
    let gate = Arc::new(watch::Sender::new(false));
    let build = |started: Arc<AtomicUsize>,
                 dropped: Arc<AtomicUsize>,
                 gate: Arc<watch::Sender<bool>>| {
        let s1 = Arc::clone(&started);
        let d1 = Arc::clone(&dropped);
        let g1 = Arc::clone(&gate);
        let s2 = Arc::clone(&started);
        let d2 = Arc::clone(&dropped);
        let g2 = Arc::clone(&gate);
        App::new()
            .layout(shell)
            .page_with(
                "/layout",
                move |_: PageRequest| {
                    let s = Arc::clone(&s1);
                    let d = Arc::clone(&d1);
                    let g = Arc::clone(&g1);
                    async move {
                        let slow = async move {
                            let _drop = OnDrop(d);
                            s.fetch_add(1, Ordering::SeqCst);
                            let mut rx = g.subscribe();
                            rx.wait_for(|open| *open).await.expect("gate");
                            view! { <p>"late"</p> }
                        };
                        view! { <Suspense fallback="loading" content={slow}/> }
                    }
                },
                &[panicking_layout.into_layout()],
            )
            .route("/island", move |_: PageRequest| {
                let s = Arc::clone(&s2);
                let d = Arc::clone(&d2);
                let g = Arc::clone(&g2);
                async move {
                    let slow = async move {
                        let _drop = OnDrop(d);
                        s.fetch_add(1, Ordering::SeqCst);
                        let mut rx = g.subscribe();
                        rx.wait_for(|open| *open).await.expect("gate");
                        view! { <p>"late"</p> }
                    };
                    view! { <BoomIsland/><Suspense fallback="loading" content={slow}/> }
                }
            })
            .route("/late", |_: PageRequest| async {
                async fn late_panic() -> View {
                    tokio::task::yield_now().await;
                    panic!("secret-late-part");
                }
                view! { <Suspense fallback="loading" content={late_panic()} error="part failed"/> }
            })
            .route("/ready-boundary", |_: PageRequest| async {
                view! { <Suspense fallback="loading" content={async { panicking_dynamic() }} error="ready failed"/> }
            })
            .error(custom_error)
    };

    for (path, secret, expected_started, expected_dropped) in [
        ("/layout", SECRET_LAYOUT, 0, 0),
        ("/island", SECRET_ISLAND, 1, 1),
    ] {
        started.store(0, Ordering::SeqCst);
        dropped.store(0, Ordering::SeqCst);
        let (status, _, body) = send(
            build(
                Arc::clone(&started),
                Arc::clone(&dropped),
                Arc::clone(&gate),
            ),
            path,
        )
        .await;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR, "{path}");
        assert!(body.contains("Custom error page"), "{path}: {body}");
        assert!(!body.contains("<weave-suspense"), "{path}: {body}");
        assert!(!body.contains("<weave-part"), "{path}: {body}");
        assert!(!body.contains(secret), "{path}: {body}");
        // Layout panics run before the first poll; island panics run after the
        // first poll and drop the pending boundary before sending any bytes.
        assert_eq!(started.load(Ordering::SeqCst), expected_started, "{path}");
        assert_eq!(dropped.load(Ordering::SeqCst), expected_dropped, "{path}");
    }

    let (status, _, body) = send(
        build(
            Arc::clone(&started),
            Arc::clone(&dropped),
            Arc::clone(&gate),
        ),
        "/late",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains(">part failed</weave-part>"), "{body}");
    assert!(!body.contains("secret-late-part"), "{body}");

    let (status, _, body) = send(
        build(
            Arc::clone(&started),
            Arc::clone(&dropped),
            Arc::clone(&gate),
        ),
        "/ready-boundary",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains(">ready failed</weave-suspense>"), "{body}");
    assert!(!body.contains(SECRET_DYNAMIC), "{body}");
}

#[tokio::test]
async fn head_requests_handle_layout_and_island_panics() {
    let app = || {
        App::new()
            .layout(shell)
            .page_with(
                "/layout",
                |_: PageRequest| async { view! { <p>"ok"</p> } },
                &[panicking_layout.into_layout()],
            )
            .route("/island", |_: PageRequest| async {
                view! { <BoomIsland/><Suspense fallback="…" content={std::future::pending::<View>()}/> }
            })
            .not_found(|_: PageRequest| async { view! { <BoomIsland/> } })
            .error(|_: PageRequest| async { view! { <BoomIsland/> } })
            .route("/fail", |_: PageRequest| async {
                PageResult::Error("boom".to_owned())
            })
    };

    for (path, expected) in [
        ("/layout", StatusCode::INTERNAL_SERVER_ERROR),
        ("/island", StatusCode::INTERNAL_SERVER_ERROR),
        ("/missing", StatusCode::NOT_FOUND),
        ("/fail", StatusCode::INTERNAL_SERVER_ERROR),
    ] {
        let (status, _, body) = head(app(), path).await;
        assert_eq!(status, expected, "{path}");
        assert!(body.is_empty(), "{path}: {body}");
    }
}

#[tokio::test]
async fn static_export_reports_layout_and_island_panic_reason() {
    let temp = Temp::new("layout-island-panic");
    let out = temp.join("out");
    let err = App::new()
        .public_dir(temp.join("no-public"))
        .package_dir(temp.join("no-pkg"))
        .layout(shell)
        .page_with(
            "/layout",
            |_: PageRequest| async {
                view! { <p>"ok"</p> }
            },
            &[panicking_layout.into_layout()],
        )
        .route("/island", |_: PageRequest| async {
            view! { <BoomIsland/> }
        })
        .not_found(|_: PageRequest| async {
            view! { <BoomIsland/> }
        })
        .static_site(StaticSite::new())
        .export(&out)
        .await
        .expect_err("export should fail");
    let problems = err.problems();
    for path in ["/layout", "/island"] {
        let line = problems
            .iter()
            .find(|line| line.starts_with(&format!("{path}:")))
            .unwrap_or_else(|| panic!("missing problem for {path}: {problems:?}"));
        assert!(line.contains("500"), "{line}");
        assert!(line.contains("a layout or an island panicked"), "{line}");
        assert!(!line.contains("the request panicked"), "{line}");
        assert!(!line.contains(SECRET_LAYOUT), "{line}");
        assert!(!line.contains(SECRET_ISLAND), "{line}");
    }
    let not_found_line = problems
        .iter()
        .find(|line| line.starts_with("/404.html:"))
        .unwrap_or_else(|| panic!("missing problem for /404.html: {problems:?}"));
    assert!(not_found_line.contains("500"), "{not_found_line}");
    assert!(
        !not_found_line.contains("the request panicked"),
        "{not_found_line}"
    );
    assert!(!not_found_line.contains(SECRET_ISLAND), "{not_found_line}");
}

#[test]
fn stderr_logs_one_line_with_path_and_reason_without_panic_message() {
    const CHILD: &str = "WEAVE_LAYOUT_PANIC_STDERR_CHILD";
    if std::env::var_os(CHILD).is_some() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        rt.block_on(async {
            let app = || {
                App::new()
                    .layout(shell)
                    .page_with(
                        "/bad-layout",
                        |_: PageRequest| async {
                            view! { <p>"ok"</p> }
                        },
                        &[panicking_layout.into_layout()],
                    )
                    .route("/bad-island", |_: PageRequest| async {
                        view! { <BoomIsland/> }
                    })
                    .not_found(|_: PageRequest| async {
                        view! { <BoomIsland/> }
                    })
                    .error(|_: PageRequest| async {
                        view! { <BoomIsland/> }
                    })
            };
            let _ = send(app(), "/bad-layout").await;
            let _ = send(app(), "/bad-island").await;
            let _ = send(app(), "/missing").await;
        });
        return;
    }

    let out = std::process::Command::new(std::env::current_exe().expect("test binary"))
        .env(CHILD, "1")
        .args([
            "--exact",
            "layout_panic::stderr_logs_one_line_with_path_and_reason_without_panic_message",
            "--nocapture",
        ])
        .output()
        .expect("run child");
    assert!(out.status.success(), "{out:?}");
    let stderr = String::from_utf8_lossy(&out.stderr);
    let weave_lines: Vec<&str> = stderr
        .lines()
        .filter(|line| line.starts_with("weave: "))
        .collect();
    for expected in [
        "weave: /bad-layout: a layout or an island panicked",
        "weave: /bad-island: a layout or an island panicked",
        "weave: /missing: a layout or an island panicked",
    ] {
        assert!(
            weave_lines.contains(&expected),
            "missing {expected:?} in {weave_lines:?}"
        );
    }
    // Each of the two page panics also triggers the panicking error page.
    assert_eq!(
        weave_lines.len(),
        5,
        "expected exact weave log lines: {weave_lines:?}"
    );
    for line in weave_lines {
        assert!(!line.contains(SECRET_LAYOUT), "{line}");
        assert!(!line.contains(SECRET_ISLAND), "{line}");
    }
}

#[tokio::test(flavor = "current_thread")]
async fn panic_leaves_no_styles_open_island_or_signals_on_same_thread() {
    fn clean_layout(page: View) -> View {
        view! {
            <html>
                <head>
                    <link rel="stylesheet" href=asset("/style.css")/>
                </head>
                <body>{page}</body>
            </html>
        }
    }
    async fn clean_error(_: PageRequest) -> View {
        view! { <div class=clean_style::other><CleanIsland/></div> }
    }
    async fn clean_page(_: PageRequest) -> View {
        view! { <div class=clean_style::other><CleanIsland/></div> }
    }
    let build = || {
        App::new()
            .public_dir(PUBLIC_DIR)
            .package("hello")
            .with_islands()
            .layout(clean_layout)
            .route("/clean", clean_page)
            .route("/panic-island", |_: PageRequest| async {
                view! { <BoomDuringRenderIsland/> }
            })
            .page_with(
                "/panic-layout",
                |_: PageRequest| async {
                    view! { <div class=panic_style::late><BoomDuringRenderIsland/></div> }
                },
                &[panicking_layout.into_layout()],
            )
            .error(clean_error)
    };

    // Baseline on a fresh app with no prior panic.
    let fresh_error_app = App::new()
        .public_dir(PUBLIC_DIR)
        .package("hello")
        .with_islands()
        .layout(clean_layout)
        .route("/err", clean_error);
    let (_, fresh_err_headers, fresh_err_body) = send(fresh_error_app, "/err").await;
    let (fresh_status, fresh_headers, fresh_body) = send(build(), "/clean").await;
    let hashed_style = format!("/style.{}.css", guide_style_hash());
    assert!(fresh_body.contains(&hashed_style), "{fresh_body}");
    assert!(fresh_err_body.contains(&hashed_style), "{fresh_err_body}");
    assert_eq!(fresh_status, StatusCode::OK);

    // Same thread: trigger both island panic and layout panic, then verify the
    // error page and the next normal request match the fresh baselines byte-for-byte.
    let router = build().into_router();
    for path in ["/panic-island", "/panic-layout"] {
        let res = router
            .clone()
            .oneshot(Request::get(path).body(Body::empty()).unwrap())
            .await
            .expect("error response");
        assert_eq!(res.status(), StatusCode::INTERNAL_SERVER_ERROR, "{path}");
        let err_headers = res.headers().clone();
        let err_body = String::from_utf8(
            res.into_body()
                .collect()
                .await
                .expect("bytes")
                .to_bytes()
                .to_vec(),
        )
        .expect("utf-8");
        assert_eq!(err_body, fresh_err_body, "{path}: error page leaked state");
        assert_eq!(
            err_headers.get(CACHE_CONTROL),
            fresh_err_headers.get(CACHE_CONTROL),
            "{path}"
        );
        assert!(err_body.contains(&hashed_style), "{path}: {err_body}");
        assert!(
            err_body.contains("data-shared=\"clean\""),
            "{path}: {err_body}"
        );
        assert!(
            !err_body.contains("secret-leaked-shared"),
            "{path}: {err_body}"
        );

        let next = router
            .clone()
            .oneshot(Request::get("/clean").body(Body::empty()).unwrap())
            .await
            .expect("next response");
        assert_eq!(next.status(), StatusCode::OK, "{path}");
        let next_headers = next.headers().clone();
        let next_body = String::from_utf8(
            next.into_body()
                .collect()
                .await
                .expect("bytes")
                .to_bytes()
                .to_vec(),
        )
        .expect("utf-8");
        assert_eq!(next_body, fresh_body, "{path}: next request leaked state");
        assert_eq!(next_headers, fresh_headers, "{path}");
    }
}

struct ScopeDropMark;

thread_local! {
    static SCOPE_CLEANED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static SCOPE_DROPPED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

impl Drop for ScopeDropMark {
    fn drop(&mut self) {
        SCOPE_DROPPED.set(true);
    }
}

fn reset_scope_flags() {
    SCOPE_CLEANED.set(false);
    SCOPE_DROPPED.set(false);
}

#[island]
fn BodyPanicIsland() -> View {
    let _ = signal(ScopeDropMark);
    weave::on_cleanup(|| SCOPE_CLEANED.set(true));
    panic!("{SECRET_ISLAND}");
}

#[island]
fn NestedBodyPanicIsland() -> View {
    view! { <div><BodyPanicIsland/></div> }
}

#[island]
fn CleanupPanicIsland() -> View {
    let _ = signal(ScopeDropMark);
    weave::on_cleanup(|| panic!("secret-cleanup-panic-273"));
    view! { <p>"ok"</p> }
}

#[island]
fn CleanupAndRenderPanicIsland() -> View {
    let _ = signal(ScopeDropMark);
    weave::on_cleanup(|| panic!("secret-cleanup-panic-273"));
    let boom = View::Dynamic(Box::new(|| panic!("{SECRET_ISLAND_RENDER}")));
    view! { <div>{boom}</div> }
}

#[tokio::test(flavor = "current_thread")]
async fn a_panicking_island_body_releases_its_scope_on_page_and_suspense() {
    let app = || {
        App::new()
            .layout(shell)
            .route("/outer", |_: PageRequest| async {
                view! { <BodyPanicIsland/> }
            })
            .route("/nested", |_: PageRequest| async {
                view! { <NestedBodyPanicIsland/> }
            })
            .route("/suspense-outer", |_: PageRequest| async {
                view! { <Suspense fallback="…" content={async { view! { <BodyPanicIsland/> } }} error="part failed"/> }
            })
            .route("/suspense-nested", |_: PageRequest| async {
                view! { <Suspense fallback="…" content={async { view! { <NestedBodyPanicIsland/> } }} error="part failed"/> }
            })
            .error(custom_error)
    };

    for (path, expected_status, expected_text) in [
        (
            "/outer",
            StatusCode::INTERNAL_SERVER_ERROR,
            "Custom error page",
        ),
        (
            "/nested",
            StatusCode::INTERNAL_SERVER_ERROR,
            "Custom error page",
        ),
        ("/suspense-outer", StatusCode::OK, "part failed"),
        ("/suspense-nested", StatusCode::OK, "part failed"),
    ] {
        reset_scope_flags();
        let (status, _, body) = send(app(), path).await;
        assert_eq!(status, expected_status, "{path}");
        assert!(body.contains(expected_text), "{path}: {body}");
        assert!(!body.contains(SECRET_ISLAND), "{path}: {body}");
        assert!(SCOPE_CLEANED.get(), "{path}: cleanup must run");
        assert!(SCOPE_DROPPED.get(), "{path}: signal must be dropped");
    }
}

#[tokio::test(flavor = "current_thread")]
async fn a_panicking_cleanup_in_a_page_or_suspense_still_releases_signals() {
    let app = || {
        App::new()
            .layout(shell)
            .route("/page", |_: PageRequest| async {
                view! { <CleanupPanicIsland/> }
            })
            .route("/suspense", |_: PageRequest| async {
                view! { <Suspense fallback="…" content={async { view! { <CleanupPanicIsland/> } }} error="part failed"/> }
            })
            .error(custom_error)
    };

    for (path, expected_status, expected_text) in [
        (
            "/page",
            StatusCode::INTERNAL_SERVER_ERROR,
            "Custom error page",
        ),
        ("/suspense", StatusCode::OK, "part failed"),
    ] {
        reset_scope_flags();
        let (status, _, body) = send(app(), path).await;
        assert_eq!(status, expected_status, "{path}");
        assert!(body.contains(expected_text), "{path}: {body}");
        assert!(!body.contains("secret-cleanup-panic-273"), "{path}: {body}");
        assert!(SCOPE_DROPPED.get(), "{path}: signal must be dropped");
    }
}

#[test]
fn a_cleanup_that_panics_during_unwind_does_not_abort() {
    const CHILD: &str = "WEAVE_CLEANUP_UNWIND_CHILD";
    if std::env::var_os(CHILD).is_some() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        rt.block_on(async {
            let app = || {
                App::new()
                    .layout(shell)
                    .route("/page", |_: PageRequest| async {
                        view! { <CleanupAndRenderPanicIsland/> }
                    })
                    .route("/suspense", |_: PageRequest| async {
                        view! { <Suspense fallback="…" content={async { view! { <CleanupAndRenderPanicIsland/> } }} error="part failed"/> }
                    })
                    .route("/clean", |_: PageRequest| async {
                        view! { <p>"clean ok"</p> }
                    })
                    .error(custom_error)
            };
            let router = app().into_router();
            for (path, expected_status, expected_text) in [
                ("/page", StatusCode::INTERNAL_SERVER_ERROR, "Custom error page"),
                ("/suspense", StatusCode::OK, "part failed"),
                ("/clean", StatusCode::OK, "clean ok"),
            ] {
                reset_scope_flags();
                let res = router
                    .clone()
                    .oneshot(Request::get(path).body(Body::empty()).unwrap())
                    .await
                    .expect("response");
                assert_eq!(res.status(), expected_status, "{path}");
                let body = String::from_utf8(
                    res.into_body()
                        .collect()
                        .await
                        .expect("bytes")
                        .to_bytes()
                        .to_vec(),
                )
                .expect("utf-8");
                assert!(body.contains(expected_text), "{path}: {body}");
                assert!(!body.contains("secret-cleanup-panic-273"), "{path}: {body}");
                assert!(!body.contains(SECRET_ISLAND_RENDER), "{path}: {body}");
                if path != "/clean" {
                    assert!(SCOPE_DROPPED.get(), "{path}: signal must be dropped");
                }
            }
        });
        return;
    }

    let out = std::process::Command::new(std::env::current_exe().expect("test binary"))
        .env(CHILD, "1")
        .args([
            "--exact",
            "layout_panic::a_cleanup_that_panics_during_unwind_does_not_abort",
            "--nocapture",
        ])
        .output()
        .expect("run child");
    assert!(out.status.success(), "{out:?}");
}

#[tokio::test]
async fn head_and_action_preserve_asked_when_layout_panics() {
    let head_app = App::new()
        .streaming(false)
        .timeout(None)
        .layout(shell)
        .page_with(
            "/layout",
            |_: PageRequest| async {
                view! { <p>"ok"</p> }
            },
            &[panicking_layout.into_layout()],
        )
        .error(|_: PageRequest| async {
            view! { <Suspense fallback="loading" content={std::future::pending::<View>()}/> }
        });
    let (status, _, body) =
        tokio::time::timeout(std::time::Duration::from_secs(5), head(head_app, "/layout"))
            .await
            .expect("HEAD error page must not wait for pending suspense");
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert!(body.is_empty(), "{body}");

    let action_app = App::new()
        .streaming(true)
        .timeout(None)
        .layout(shell)
        .page_with(
            "/action",
            |_: PageRequest| async {
                view! { <form method="post"></form> }
            },
            &[panicking_layout.into_layout()],
        )
        .action("/action", |_: PageRequest| async {
            view! { <p>"saved"</p> }
        })
        .error(|_: PageRequest| async {
            view! { <Suspense fallback="loading" content={async { "error ready" }}/> }
        });
    let (status, _, body) = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        post(action_app, "/action", &[FORM], "a=1"),
    )
    .await
    .expect("action error page must answer promptly");
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert!(body.contains("error ready"), "{body}");
    assert!(!body.contains(SECRET_LAYOUT), "{body}");
}
