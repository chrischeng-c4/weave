//! Integration tests: requests to the example app `hello`, without a network.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use tower::ServiceExt;
use weave::{App, PageRequest, PageResult, View, view};

async fn get_from(app: App, path: &str) -> (StatusCode, String) {
    let request = Request::builder()
        .uri(path)
        .body(Body::empty())
        .expect("the request is valid");
    let response = app
        .into_router()
        .oneshot(request)
        .await
        .expect("the router does not fail");
    let status = response.status();
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("the body can be read")
        .to_bytes();
    let body = String::from_utf8(bytes.to_vec()).expect("the body is UTF-8");
    (status, body)
}

async fn get(path: &str) -> (StatusCode, String) {
    get_from(hello::app(), path).await
}

#[tokio::test]
async fn index_page_has_no_script() {
    let (status, body) = get("/").await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.starts_with("<!DOCTYPE html><html"), "{body}");
    assert!(body.contains("<h1>Hello, weave</h1>"), "{body}");
    assert!(!body.contains("<script"), "{body}");
}

#[tokio::test]
async fn dynamic_param_is_rendered() {
    let (status, body) = get("/blog/abc").await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("<h1>Post: abc</h1>"), "{body}");
    assert!(!body.contains("<script"), "{body}");
}

#[tokio::test]
async fn island_page_has_marker_and_script() {
    let (status, body) = get("/counter").await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("<weave-island"), "{body}");
    assert!(body.contains("data-name=\"Counter\""), "{body}");
    assert!(
        body.contains("data-props=\"{&quot;initial&quot;:3}\""),
        "{body}"
    );
    assert!(body.contains("Count: 3"), "{body}");
    assert!(
        body.contains(
            "<script type=\"module\">import init from \"/_weave/hello.js\";init({module_or_path:\"/_weave/hello_bg.wasm\"});</script></body>"
        ),
        "{body}"
    );
}

#[tokio::test]
async fn unknown_path_is_404() {
    let (status, body) = get("/nope").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(body.contains("404"), "{body}");
}

#[tokio::test]
async fn text_is_escaped() {
    async fn page(request: PageRequest) -> View {
        let text = request.query("text").unwrap_or_default().to_owned();
        let title = text.clone();
        view! { <p title=title>{text}</p> }
    }
    let app = App::new().route("/echo", page);
    let (status, body) = get_from(app, "/echo?text=%3Cscript%3Ealert(%221%22)%3C/script%3E").await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        body.contains("&lt;script&gt;alert(&quot;1&quot;)&lt;/script&gt;</p>")
            || body.contains("&lt;script&gt;alert(\"1\")&lt;/script&gt;</p>"),
        "{body}"
    );
    assert!(!body.contains("<script"), "{body}");
    assert!(!body.contains("title=\"<"), "{body}");
}

#[tokio::test]
async fn page_can_redirect_and_refuse() {
    async fn page(request: PageRequest) -> PageResult {
        match request.param("id") {
            Some("old") => PageResult::Redirect("/item/new".to_owned()),
            Some("new") => view! { <p>"new"</p> }.into(),
            _ => PageResult::NotFound,
        }
    }
    let app = || App::new().route("/item/{id}", page);
    let (status, _) = get_from(app(), "/item/old").await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    let (status, body) = get_from(app(), "/item/new").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, "<!DOCTYPE html><p>new</p>");
    let (status, _) = get_from(app(), "/item/other").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn package_files_are_served_and_guarded() {
    let dir = std::env::temp_dir().join(format!("weave-it-pkg-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("the folder can be made");
    std::fs::write(dir.join("hello.js"), "export default 1;").expect("the file can be written");
    let app = || hello::app().package_dir(&dir);
    let (status, body) = get_from(app(), "/_weave/hello.js").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, "export default 1;");
    let (status, _) = get_from(app(), "/_weave/missing.js").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = get_from(app(), "/_weave/%2E%2E/hello.js").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    std::fs::remove_dir_all(&dir).expect("the folder can be removed");
}

#[test]
fn view_macro_reports_errors() {
    trybuild::TestCases::new().compile_fail("tests/compile_fail/*.rs");
}
