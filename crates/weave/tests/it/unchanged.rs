//! A page without `<Suspense>` is sent byte for byte as before streaming
//! (ADR 0018). The expected texts were taken from v0.8.0.

use axum::body::Body;
use axum::http::{Method, Request};
use http_body_util::BodyExt;
use tower::ServiceExt;
use weave::{App, Csp, Security};

/// Status, every header and the body of one request.
async fn whole(app: App, method: Method, path: &str) -> String {
    let request = Request::builder()
        .method(method)
        .uri(path)
        .body(Body::empty())
        .expect("the request is valid");
    let response = app
        .into_router()
        .oneshot(request)
        .await
        .expect("the router does not fail");
    let mut out = format!("{}\n", response.status().as_u16());
    for (name, value) in response.headers() {
        out.push_str(&format!("{name}: {}\n", value.to_str().expect("text")));
    }
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("the body can be read")
        .to_bytes();
    out.push_str(std::str::from_utf8(&bytes).expect("UTF-8"));
    out
}

fn island_app(csp: Csp) -> App {
    hello::app().security(Security::new().csp(csp))
}

#[tokio::test]
async fn pages_without_a_boundary_are_byte_for_byte_the_same() {
    let cases = [
        (hello::app(), Method::GET, "/"),
        (island_app(Csp::new()), Method::GET, "/counter"),
        (
            island_app(Csp::new().strict_style_attributes()),
            Method::GET,
            "/counter",
        ),
        (island_app(Csp::new()), Method::HEAD, "/counter"),
        (island_app(Csp::new()), Method::GET, "/missing"),
    ];
    let mut actual = String::new();
    for (app, method, path) in cases {
        actual.push_str(&format!("== {method} {path}\n"));
        actual.push_str(&whole(app, method.clone(), path).await);
        actual.push('\n');
    }
    if std::env::var_os("PRINT_UNCHANGED").is_some() {
        println!("{actual}");
    }
    assert_eq!(actual, include_str!("unchanged.txt"));
}
