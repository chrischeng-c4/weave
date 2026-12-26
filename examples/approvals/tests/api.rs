//! The API of the example without a browser: what a script gets.

use approvals::api::{Detail, Item, Status};
use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use tower::ServiceExt;

const ADA: (&str, &str) = ("authorization", "Bearer demo-ada");
const BEN: (&str, &str) = ("authorization", "Bearer demo-ben");
const JSON: (&str, &str) = ("content-type", "application/json");

async fn ask(
    router: &axum::Router,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &str,
) -> (StatusCode, String) {
    let mut request = Request::builder().method(method).uri(path);
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let request = request.body(Body::from(body.to_owned())).unwrap();
    let response = router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    (status, String::from_utf8(bytes.to_vec()).unwrap())
}

fn router() -> axum::Router {
    approvals::server::server().into_router()
}

async fn titles(router: &axum::Router, login: (&str, &str)) -> Vec<String> {
    let (status, body) = ask(router, "GET", "/api/items", &[login], "").await;
    assert_eq!(status, StatusCode::OK);
    let items: Vec<Item> = serde_json::from_str(&body).unwrap();
    items.into_iter().map(|item| item.title).collect()
}

#[tokio::test]
async fn each_account_has_its_own_items() {
    let router = router();
    let ada = ["Laptop", "Train tickets", "Desk lamp"];
    assert_eq!(titles(&router, ADA).await, ada);
    assert_eq!(titles(&router, BEN).await, ["Office plants", "Headset"]);
    let (status, _) = ask(&router, "GET", "/api/items/1", &[BEN], "").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_request_without_a_login_gets_401() {
    let router = router();
    for headers in [
        &[][..],
        &[("authorization", "Bearer x")],
        &[("authorization", "x")],
    ] {
        for (method, path) in [("GET", "/api/items"), ("POST", "/api/items/1/status")] {
            let answer = ask(&router, method, path, headers, "").await;
            assert_eq!(answer, (StatusCode::UNAUTHORIZED, String::new()));
        }
    }
}

#[tokio::test]
async fn a_decision_and_a_note_are_kept() {
    let router = router();
    let path = "/api/items/1/status";
    let (status, body) = ask(&router, "POST", path, &[ADA, JSON], "\"Approved\"").await;
    assert_eq!(status, StatusCode::OK);
    let item: Item = serde_json::from_str(&body).unwrap();
    assert_eq!((item.id, item.status), (1, Status::Approved));

    let path = "/api/items/1/notes";
    let (status, body) = ask(&router, "POST", path, &[ADA, JSON], "\"why?\"").await;
    assert_eq!((status, body.as_str()), (StatusCode::NO_CONTENT, ""));
    let (_, body) = ask(&router, "GET", "/api/items/1", &[ADA], "").await;
    let detail: Detail = serde_json::from_str(&body).unwrap();
    assert_eq!(detail.notes, ["why?"]);
}

#[tokio::test]
async fn a_bad_note_a_bad_status_and_a_missing_item_change_nothing() {
    let router = router();
    let long = format!("\"{}\"", "x".repeat(201));
    for (path, body, expected) in [
        ("/api/items/1/notes", "\"  \"", 422),
        ("/api/items/1/notes", &long, 422),
        ("/api/items/1/status", "\"Lost\"", 422),
        ("/api/items/9/status", "\"Approved\"", 404),
    ] {
        let (status, _) = ask(&router, "POST", path, &[ADA, JSON], body).await;
        assert_eq!(status.as_u16(), expected, "{path} {body}");
    }
    let (_, body) = ask(&router, "GET", "/api/items/1", &[ADA], "").await;
    assert!(
        serde_json::from_str::<Detail>(&body)
            .unwrap()
            .notes
            .is_empty()
    );
}

// The rules of `App::api`.

#[tokio::test]
async fn a_change_from_another_site_is_refused_and_changes_nothing() {
    let router = router();
    for origin in ["https://evil.example", "https://blog.example.com", "null"] {
        let headers = [ADA, JSON, ("host", "app.example.com"), ("origin", origin)];
        for (path, body) in [
            ("/api/items/1/status", "\"Approved\""),
            ("/api/items/1/notes", "\"why?\""),
        ] {
            let answer = ask(&router, "POST", path, &headers, body).await;
            let text = r#"{"status":403,"message":"this request does not come from this site"}"#;
            assert_eq!(answer, (StatusCode::FORBIDDEN, text.to_owned()));
        }
    }
    let (_, body) = ask(&router, "GET", "/api/items", &[ADA], "").await;
    let items: Vec<Item> = serde_json::from_str(&body).unwrap();
    assert!(items.iter().all(|item| item.status == Status::Open));
    let (_, body) = ask(&router, "GET", "/api/items/1", &[ADA], "").await;
    assert!(
        serde_json::from_str::<Detail>(&body)
            .unwrap()
            .notes
            .is_empty()
    );
}

#[tokio::test]
async fn an_unknown_path_and_a_wrong_method_give_json() {
    let router = router();
    for (method, path, expected) in [
        ("GET", "/api/nope", StatusCode::NOT_FOUND),
        ("DELETE", "/api/items", StatusCode::METHOD_NOT_ALLOWED),
    ] {
        let (status, body) = ask(&router, method, path, &[ADA], "").await;
        assert_eq!(status, expected);
        let error: weave::ServerFnError = serde_json::from_str(&body).unwrap();
        assert_eq!(error.status(), expected.as_u16());
    }
}
