//! A post from the page of another app on the same origin (ADR 0011, decision
//! 17): the server refuses it before anything of the app runs. What the browser
//! does then is in `examples/todos/tests/two_apps_forms.rs`.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::Request;
use axum::http::header::{CONNECTION, CONTENT_LENGTH};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::middleware::{Next, from_fn};
use axum::routing::{get, post};
use futures_util::stream;
use http_body_util::BodyExt;
use tower::ServiceExt;
use weave::{App, PageRequest, Security, view};

const REFUSED: &str = "weave-refused";
const MARK: (&str, &str) = ("content-language", "x-weave");
const HERE: (&str, &str) = ("sec-fetch-site", "same-origin");

/// How often the middleware and the handlers ran.
#[derive(Clone, Default)]
struct Ran(Arc<AtomicUsize>);

impl Ran {
    fn add(&self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }

    fn take(&self) -> usize {
        self.0.swap(0, Ordering::SeqCst)
    }
}

/// `/save` is an action, `/raw` a route of `App::merge`, `/api/raw` one of
/// `App::api`. A request to one of them counts two times: in the middleware and
/// in the handler.
fn app(ran: &Ran) -> App {
    let (action, raw, api, outer) = (ran.clone(), ran.clone(), ran.clone(), ran.clone());
    let route = |path: &str, ran: Ran| {
        Router::new().route(
            path,
            post(move || async move {
                ran.add();
                "raw"
            }),
        )
    };
    App::new()
        .route("/save", |_: PageRequest| async {
            view! { <p>"Form"</p> }
        })
        .action("/save", move |_: PageRequest| {
            action.add();
            async {
                view! { <p>"Saved"</p> }
            }
        })
        .merge(route("/raw", raw))
        .api(route("/api/raw", api))
        .middleware(move |router| {
            let outer = outer.clone();
            router.layer(from_fn(move |request: Request, next: Next| {
                outer.add();
                next.run(request)
            }))
        })
}

async fn ask(
    router: Router,
    method: Method,
    path: &str,
    headers: &[(&str, &str)],
    body: Body,
) -> (StatusCode, HeaderMap, String) {
    let mut request = Request::builder()
        .method(method)
        .uri(path)
        .header("content-type", "application/x-www-form-urlencoded");
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let request = request.body(body).expect("the request is valid");
    let response = router.oneshot(request).await.expect("an answer");
    let (parts, body) = response.into_parts();
    let bytes = body.collect().await.expect("a body").to_bytes();
    let text = String::from_utf8_lossy(&bytes).into_owned();
    (parts.status, parts.headers, text)
}

async fn send_post(
    router: Router,
    path: &str,
    headers: &[(&str, &str)],
) -> (StatusCode, HeaderMap, String) {
    ask(router, Method::POST, path, headers, Body::from("a=1")).await
}

/// The two ways to have a prefix, and the prefix that the server sees.
fn ways(app: impl Fn() -> App) -> [(Router, &'static str); 2] {
    [
        (app().base_path_nested("/admin").into_router(), "/admin"),
        (app().base_path("/admin").into_router(), ""),
    ]
}

#[tokio::test]
async fn a_post_from_the_page_of_another_app_is_refused_before_anything_runs() {
    let ran = Ran::default();
    let mut answers = Vec::new();
    for (router, seen) in ways(|| app(&ran)) {
        for page in ["/", "/cart?to=/admin/", "/administrator", "/shop/admin/"] {
            let from = format!("https://example.com{page}");
            for path in ["/save", "/raw", "/api/raw", "/nothing"] {
                let headers = [HERE, MARK, ("referer", from.as_str())];
                let (status, headers, body) =
                    send_post(router.clone(), &format!("{seen}{path}"), &headers).await;
                assert_eq!(status, StatusCode::PRECONDITION_FAILED, "{page} {path}");
                assert!(headers.contains_key(REFUSED), "{page} {path}");
                assert_eq!(ran.take(), 0, "{page} {path}");
                answers.push((headers, body));
            }
        }
    }
    // The answer says nothing about the app or the path.
    answers.dedup();
    assert_eq!(answers.len(), 1, "{answers:?}");
    assert!(!answers[0].1.contains("admin"), "{answers:?}");
}

#[tokio::test]
async fn a_post_from_a_page_of_the_app_is_taken() {
    let ran = Ran::default();
    for (router, seen) in ways(|| app(&ran)) {
        for page in ["/admin", "/admin/", "/admin/save?x=1", "/admin?x"] {
            let from = format!("https://example.com{page}");
            let headers = [HERE, MARK, ("referer", from.as_str())];
            let (status, headers, _) =
                send_post(router.clone(), &format!("{seen}/save"), &headers).await;
            assert_eq!(status, StatusCode::OK, "{page}");
            assert!(!headers.contains_key(REFUSED), "{page}");
            assert_eq!(ran.take(), 2, "{page}");
        }
    }
}

/// The browser itself, an older script, or a proxy that removes the `referer`:
/// nobody would send the post again.
#[tokio::test]
async fn a_post_without_the_mark_or_without_the_page_is_taken() {
    let ran = Ran::default();
    let other = ("referer", "https://example.com/");
    let cases: [&[(&str, &str)]; 6] = [
        &[HERE, other],
        &[HERE, other, ("content-language", "en")],
        &[HERE, MARK],
        &[HERE, MARK, ("referer", "")],
        &[HERE, MARK, ("referer", "about:blank")],
        &[HERE],
    ];
    for headers in cases {
        for (router, seen) in ways(|| app(&ran)) {
            let (status, _, _) = send_post(router, &format!("{seen}/save"), headers).await;
            assert_eq!(status, StatusCode::OK, "{headers:?}");
            assert_eq!(ran.take(), 2, "{headers:?}");
        }
    }
}

#[tokio::test]
async fn an_app_at_the_root_refuses_no_page() {
    let ran = Ran::default();
    for page in ["https://example.com/", "https://example.com/admin/"] {
        let headers = [HERE, MARK, ("referer", page)];
        let (status, _, _) = send_post(app(&ran).into_router(), "/save", &headers).await;
        assert_eq!(status, StatusCode::OK, "{page}");
        assert_eq!(ran.take(), 2, "{page}");
    }
}

/// A link or a redirect that leads here is a GET, also when it has the headers.
#[tokio::test]
async fn only_a_post_is_refused() {
    let ran = Ran::default();
    let headers = [HERE, MARK, ("referer", "https://example.com/")];
    for (router, seen) in ways(|| app(&ran)) {
        let path = format!("{seen}/save");
        let (status, _, _) = ask(router, Method::GET, &path, &headers, Body::empty()).await;
        assert_eq!(status, StatusCode::OK);
    }
}

#[tokio::test]
async fn the_check_of_the_origin_comes_first() {
    let ran = Ran::default();
    let evil = [
        ("origin", "https://evil.example"),
        ("sec-fetch-site", "cross-site"),
        MARK,
        ("referer", "https://evil.example/"),
    ];
    for (router, seen) in ways(|| app(&ran)) {
        for (path, status, runs) in [
            ("/save", StatusCode::FORBIDDEN, 1),
            ("/api/raw", StatusCode::FORBIDDEN, 1),
            // `App::merge` has no check of the origin.
            ("/raw", StatusCode::OK, 2),
        ] {
            let got = send_post(router.clone(), &format!("{seen}{path}"), &evil).await;
            assert_eq!(got.0, status, "{path}");
            assert!(!got.1.contains_key(REFUSED), "{path}");
            assert_eq!(ran.take(), runs, "{path}");
        }
    }
    // Without the check, the post of another app is refused all the same.
    let open = || app(&ran).security(Security::new().no_origin_check());
    for (router, seen) in ways(open) {
        let (status, _, _) = send_post(router, &format!("{seen}/save"), &evil).await;
        assert_eq!(status, StatusCode::PRECONDITION_FAILED);
        assert_eq!(ran.take(), 0);
    }
}

/// Firefox gets the answer only when the body was read (ADR 0038).
#[tokio::test]
async fn the_body_of_a_refused_post_is_read_to_a_bound() {
    const PIECE: usize = 1000;
    let limit = 10 * PIECE;
    // 20 times the limit and 64 KiB, in pieces.
    let bound = (20 * limit + 64 * 1024).div_ceil(PIECE);
    for (pieces, declared, read, closes) in [
        (150, true, 150, false),
        (150, false, 150, false),
        (400, false, bound, true),
        (400, true, 0, true),
    ] {
        let taken = Ran::default();
        let count = taken.clone();
        let body = Body::from_stream(stream::iter((0..pieces).map(move |_| {
            count.add();
            Ok::<_, std::io::Error>(Bytes::from(vec![b'a'; PIECE]))
        })));
        let body = if declared {
            sized(body, pieces * PIECE)
        } else {
            body
        };
        let ran = Ran::default();
        let router = app(&ran)
            .body_limit(limit)
            .base_path("/admin")
            .into_router();
        let length = (pieces * PIECE).to_string();
        let mut headers = vec![HERE, MARK, ("referer", "https://example.com/")];
        if declared {
            headers.push((CONTENT_LENGTH.as_str(), &length));
        }
        let (status, headers, _) = ask(router, Method::POST, "/save", &headers, body).await;
        assert_eq!(status, StatusCode::PRECONDITION_FAILED);
        assert_eq!(
            headers.contains_key(CONNECTION),
            closes,
            "{pieces} {declared}"
        );
        assert_eq!(taken.take(), read, "{pieces} {declared}");
        assert_eq!(ran.take(), 0);
    }
}

/// A body that knows its length, as the one of hyper does.
fn sized(body: Body, length: usize) -> Body {
    use http_body::{Body as HttpBody, Frame, SizeHint};
    use std::pin::Pin;
    use std::task::{Context, Poll};

    struct Sized(Body, u64);
    impl HttpBody for Sized {
        type Data = Bytes;
        type Error = axum::Error;
        fn poll_frame(
            mut self: Pin<&mut Self>,
            context: &mut Context<'_>,
        ) -> Poll<Option<Result<Frame<Bytes>, axum::Error>>> {
            let frame = Pin::new(&mut self.0).poll_frame(context);
            if let Poll::Ready(Some(Ok(frame))) = &frame {
                self.1 -= frame.data_ref().map_or(0, |data| data.len() as u64);
            }
            frame
        }
        fn size_hint(&self) -> SizeHint {
            SizeHint::with_exact(self.1)
        }
    }
    Body::new(Sized(body, length as u64))
}

/// Both apps in one program: the inner app of `/shop` and `/shop/admin`.
#[tokio::test]
async fn an_app_below_the_prefix_of_another_one_refuses_its_pages() {
    let (shop, admin) = (Ran::default(), Ran::default());
    let router = app(&shop)
        .base_path_nested("/shop")
        .into_router()
        .merge(app(&admin).base_path_nested("/shop/admin").into_router())
        .route("/health", get(|| async { "ok" }));
    let headers = [HERE, MARK, ("referer", "https://example.com/shop/cart")];
    let (status, _, _) = send_post(router.clone(), "/shop/admin/save", &headers).await;
    assert_eq!(status, StatusCode::PRECONDITION_FAILED);
    let (status, _, _) = send_post(router, "/shop/save", &headers).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!((shop.take(), admin.take()), (2, 0));
}
