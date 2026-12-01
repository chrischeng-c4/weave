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

#[tokio::test]
async fn failed_page_gives_500_without_the_message() {
    async fn fails(_request: PageRequest) -> Result<View, String> {
        Err("secret detail".to_owned())
    }
    async fn panics(request: PageRequest) -> View {
        assert!(request.path().is_empty(), "secret panic");
        View::Empty
    }
    async fn error(_request: PageRequest) -> View {
        view! { <p>"Something went wrong"</p> }
    }
    let plain = || App::new().route("/fails", fails).route("/panics", panics);
    for path in ["/fails", "/panics"] {
        let (status, body) = get_from(plain(), path).await;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
        assert!(body.contains("500"), "{body}");
        assert!(!body.contains("secret"), "{body}");

        let (status, body) = get_from(plain().error(error), path).await;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(body, "<!DOCTYPE html><p>Something went wrong</p>");
    }
}

#[tokio::test]
async fn not_found_page_and_static_files() {
    fn layout(page: View) -> View {
        view! { <main>{page}</main> }
    }
    async fn home(_request: PageRequest) -> View {
        view! { <p>"home"</p> }
    }
    async fn missing(request: PageRequest) -> View {
        let path = request.path().to_owned();
        view! { <p>"No page at " {path}</p> }
    }
    let dir = std::env::temp_dir().join(format!("weave-it-public-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("css")).expect("the folder can be made");
    std::fs::write(dir.join("css/site.css"), "p{}").expect("the file can be written");
    std::fs::write(dir.join("home"), "file").expect("the file can be written");
    std::fs::write(dir.join(".secret"), "hidden").expect("the file can be written");
    let app = || {
        App::new()
            .layout(layout)
            .route("/home", home)
            .not_found(missing)
            .public_dir(&dir)
    };
    let (status, body) = get_from(app(), "/css/site.css").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, "p{}");
    // A page has priority over a file with the same path.
    let (_, body) = get_from(app(), "/home").await;
    assert_eq!(body, "<!DOCTYPE html><main><p>home</p></main>");
    for path in ["/.secret", "/%2E%2E/css/site.css", "/css", "/nope"] {
        let (status, body) = get_from(app(), path).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
        assert!(
            body.starts_with("<!DOCTYPE html><main><p>No page at "),
            "{body}"
        );
    }
    std::fs::remove_dir_all(&dir).expect("the folder can be removed");
}

#[test]
fn view_macro_reports_errors() {
    trybuild::TestCases::new().compile_fail("tests/compile_fail/*.rs");
}
