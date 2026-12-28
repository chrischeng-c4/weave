//! Integration tests: requests to the example apps `hello` and `guide`, without a
//! network.

// `view!` must not make the compiler report its braces and parentheses.
// `view_macro_has_no_lint_warnings` holds the forms that did.
#![deny(unused_parens, unused_braces)]

mod api;
mod assets;
mod base_path;
mod compressed;
mod drain;
mod events;
mod foreign;
mod frame;
mod layout_panic;
mod layout_request;
mod links;
mod package;
mod response_edges;
mod seo;
mod sessions;
mod static_export;
mod streaming;
mod strict_style;
mod styles;
mod timers;
mod two_apps;
mod unchanged;
mod upload;
mod version;
mod web_app;

use axum::body::Body;
use axum::http::header::{
    ACCEPT_ENCODING, CACHE_CONTROL, CONTENT_ENCODING, CONTENT_TYPE, ETAG, IF_NONE_MATCH, LOCATION,
    SET_COOKIE, VARY,
};
use axum::http::{HeaderMap, Request, StatusCode};
use http_body_util::BodyExt;
use tower::ServiceExt;
use weave::{
    App, Csp, Head, HeadProps, Metadata, PageRequest, PageResult, Robots, Security, Site, Sitemap,
    SitemapEntry, View, view,
};

async fn send(app: App, path: &str) -> (StatusCode, HeaderMap, String) {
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
    let headers = response.headers().clone();
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("the body can be read")
        .to_bytes();
    let body = String::from_utf8(bytes.to_vec()).expect("the body is UTF-8");
    (status, headers, body)
}

async fn get_from(app: App, path: &str) -> (StatusCode, String) {
    let (status, _, body) = send(app, path).await;
    (status, body)
}

/// A request with headers. The body stays as bytes: it can be compressed.
async fn fetch(app: App, path: &str, request: &[(&str, &str)]) -> (StatusCode, HeaderMap, Vec<u8>) {
    let mut builder = Request::builder().uri(path);
    for (name, value) in request {
        builder = builder.header(*name, *value);
    }
    let response = app
        .into_router()
        .oneshot(builder.body(Body::empty()).expect("the request is valid"))
        .await
        .expect("the router does not fail");
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("the body can be read")
        .to_bytes();
    (status, headers, bytes.to_vec())
}

fn text(headers: &HeaderMap, name: axum::http::HeaderName) -> &str {
    headers
        .get(name)
        .map_or("", |value| value.to_str().expect("the header is text"))
}

/// The example app `guide`, as its `main.rs` sets it up, with its own `public`
/// folder.
fn guide() -> App {
    guide::app()
        .site(guide::site::site())
        .security(guide::security::security())
        .public_dir(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../examples/guide/public"
        ))
}

/// The hash of the style sheet of the guide, as its name has it (ADR 0022).
fn guide_style_hash() -> String {
    use sha2::{Digest as _, Sha256};
    let css = include_bytes!("../../../../examples/guide/public/style.css");
    Sha256::digest(css)[..8]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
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
async fn the_island_loader_rejects_invalid_package_names() {
    for package in ["", "with space", "../outside", "quote\""] {
        let (status, body) = get_from(hello::app().package(package), "/counter").await;
        assert_eq!(status, StatusCode::OK);
        assert!(body.contains("<weave-island"));
        assert!(
            !body.contains("<script"),
            "unexpected loader for {package:?}"
        );
    }
    let (_, body) = get_from(hello::app().package("demo-ui_2"), "/counter").await;
    assert!(body.contains("/_weave/demo-ui_2.js"));
    assert!(body.contains("/_weave/demo-ui_2_bg.wasm"));
}

#[tokio::test]
async fn a_page_can_echo_a_request_header_as_escaped_text() {
    let app = App::default()
        .security(Security::default())
        .route("/label", |req| async move {
            weave::el("span").child(req.header("X-Label").unwrap_or_default().to_owned())
        });
    let (status, headers, bytes) = fetch(app, "/label", &[("x-label", "A < B")]).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers["x-content-type-options"], "nosniff");
    assert!(
        String::from_utf8(bytes)
            .unwrap()
            .contains("<span>A &lt; B</span>")
    );
}

#[test]
#[should_panic(expected = "App::action: there is no page with the path /missing")]
fn an_action_requires_a_registered_page() {
    let _ = App::new().action("/missing", |_| async { View::Empty });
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
    assert!(
        body.contains("Count: 3") || body.contains("Count: <!--weave:t-->3"),
        "{body}"
    );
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

/// An app whose page at `/` redirects to the `to` of the query.
fn redirects() -> App {
    fn target(request: &PageRequest) -> String {
        request.query("to").unwrap_or_default().to_owned()
    }
    App::new()
        .route("/", |request: PageRequest| async move {
            PageResult::Redirect(target(&request))
        })
        .route("/external", |request: PageRequest| async move {
            PageResult::ExternalRedirect(target(&request))
        })
}

#[tokio::test]
async fn redirect_stays_on_the_site() {
    // The query is percent-encoded, so the page gets the raw characters.
    for to in [
        "%2F%2Fevil.example",
        "%2F%5Cevil.example",
        "%5C%5Cevil.example",
        "%2F%09%2Fevil.example",
        "%2Fa%0D%0Ab",
        "https%3A%2F%2Fevil.example",
        "javascript%3Aalert(1)",
        "%20%2F%2Fevil.example",
        "docs",
        "",
    ] {
        let (status, headers, _) = send(redirects(), &format!("/?to={to}")).await;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR, "{to}");
        assert!(!headers.contains_key(LOCATION), "{to}");
    }
    for (to, location) in [
        ("%2F", "/"),
        ("%2Fdocs%3Fa%3D1%23b", "/docs?a=1#b"),
        // Text outside ASCII is encoded, and encoded text does not change.
        ("%2F%E5%8F%B0%E5%8C%97%20a", "/%E5%8F%B0%E5%8C%97%20a"),
        ("%2F%252F%252Fx", "/%2F%2Fx"),
    ] {
        let (status, headers, _) = send(redirects(), &format!("/?to={to}")).await;
        assert_eq!(status, StatusCode::SEE_OTHER, "{to}");
        assert_eq!(headers[LOCATION], location, "{to}");
    }
}

#[tokio::test]
async fn external_redirect_takes_only_http_urls() {
    for to in ["https%3A%2F%2Fexample.com%2Fa", "HTTP%3A%2F%2Fexample.com"] {
        let (status, headers, _) = send(redirects(), &format!("/external?to={to}")).await;
        assert_eq!(status, StatusCode::SEE_OTHER, "{to}");
        assert!(text(&headers, LOCATION).contains("example.com"), "{to}");
    }
    for to in [
        "%2Fdocs",
        "%2F%2Fexample.com",
        "javascript%3Aalert(1)",
        "https%3A%2F%2F",
        "https%3A%2F%2F%2Fexample.com",
        "https%3A%2F%2Fexample.com%5C%40evil.example",
        "https%3A%2F%2Fexample.com%0Ax",
    ] {
        let (status, headers, _) = send(redirects(), &format!("/external?to={to}")).await;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR, "{to}");
        assert!(!headers.contains_key(LOCATION), "{to}");
    }
}

#[tokio::test]
async fn permanent_redirect_is_308() {
    async fn page(request: PageRequest) -> PageResult {
        match request.param("kind") {
            // The order of `permanent` and `header` does not matter.
            Some("first") => PageResult::Redirect("/new".to_owned())
                .permanent()
                .header("cache-control", "no-store"),
            Some("last") => PageResult::Redirect("/new".to_owned())
                .header("cache-control", "no-store")
                .permanent(),
            Some("away") => {
                PageResult::ExternalRedirect("https://example.com/".to_owned()).permanent()
            }
            _ => PageResult::from(view! { <p>"Text"</p> }).permanent(),
        }
    }
    let app = || App::new().route("/{kind}", page);
    for path in ["/first", "/last"] {
        let (status, headers, _) = send(app(), path).await;
        assert_eq!(status, StatusCode::PERMANENT_REDIRECT, "{path}");
        assert_eq!(headers[LOCATION], "/new", "{path}");
        assert_eq!(headers[CACHE_CONTROL], "no-store", "{path}");
    }
    let (status, _) = get_from(app(), "/away").await;
    assert_eq!(status, StatusCode::PERMANENT_REDIRECT);
    let (status, _) = get_from(app(), "/view").await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn redirect_location_cannot_be_replaced() {
    async fn page(_request: PageRequest) -> PageResult {
        PageResult::Redirect("/here".to_owned()).header("location", "https://evil.example/")
    }
    let (status, headers, _) = send(App::new().route("/", page), "/").await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert!(!headers.contains_key(LOCATION));
}

fn document(page: View) -> View {
    view! {
        <html lang="en">
            <head><meta charset="utf-8"/><title>"Layout"</title></head>
            <body>{page}</body>
        </html>
    }
}

fn site() -> Site {
    Site::new("https://example.com").expect("the URL is an origin")
}

#[test]
fn site_url_must_be_an_origin() {
    for url in [
        "https://example.com",
        "https://example.com/",
        "http://localhost:3000",
        "HTTPS://[::1]:8080",
    ] {
        assert!(Site::new(url).is_ok(), "{url}");
    }
    for url in [
        "",
        "example.com",
        "ftp://example.com",
        "https://",
        "https:///",
        "https://:80",
        "https://example.com//",
        "https://example.com/base",
        "https://example.com?a=1",
        "https://example.com#a",
        "https://user@example.com",
        "https://exa mple.com",
        "https://example.com\n",
        "https://evil.example\\@example.com",
    ] {
        let error = Site::new(url).err().map(|error| error.to_string());
        assert!(error.is_some_and(|text| text.contains("origin")), "{url:?}");
    }
}

#[tokio::test]
async fn metadata_writes_the_head() {
    async fn page(_request: PageRequest) -> PageResult {
        PageResult::from(view! { <p>"Text"</p> }).meta(
            Metadata::new("台北")
                .description("Where to stay.")
                .canonical("/city/台北")
                .alternate("en", "/en/city/taipei")
                .alternate("x-default", "https://example.org/a b")
                .image("/og/taipei.png"),
        )
    }
    async fn hidden(_request: PageRequest) -> PageResult {
        PageResult::from(view! { <p>"Text"</p> })
            .meta(Metadata::new("First"))
            .meta(
                Metadata::new("Hidden")
                    .title_template("%s, hidden")
                    .noindex()
                    .nofollow(),
            )
    }
    async fn missing(_request: PageRequest) -> PageResult {
        PageResult::from(view! { <p>"No page"</p> }).meta(Metadata::new("Not found"))
    }
    let app = || {
        App::new()
            .layout(document)
            .route("/", page)
            .route("/hidden", hidden)
            .not_found(missing)
            .site(site().name("Stays").title_template("%s | Stays"))
    };
    let (_, body) = get_from(app(), "/").await;
    for item in [
        "<meta charset=\"utf-8\"><title>台北 | Stays</title>",
        "<meta name=\"description\" content=\"Where to stay.\">",
        "<meta property=\"og:title\" content=\"台北\">",
        "<meta property=\"og:description\" content=\"Where to stay.\">",
        "<meta property=\"og:type\" content=\"website\">",
        "<meta property=\"og:url\" content=\"https://example.com/city/%E5%8F%B0%E5%8C%97\">",
        "<meta property=\"og:site_name\" content=\"Stays\">",
        "<meta property=\"og:image\" content=\"https://example.com/og/taipei.png\">",
        "<meta name=\"twitter:card\" content=\"summary_large_image\">",
        "<link rel=\"canonical\" href=\"https://example.com/city/%E5%8F%B0%E5%8C%97\">",
        "<link rel=\"alternate\" hreflang=\"en\" href=\"https://example.com/en/city/taipei\">",
        "<link rel=\"alternate\" hreflang=\"x-default\" href=\"https://example.org/a%20b\">",
    ] {
        assert!(body.contains(item), "{item}: {body}");
    }
    assert!(!body.contains("name=\"robots\""), "{body}");
    assert!(!body.contains("Layout"), "{body}");

    // The second call wins, and its title form replaces the form of the site.
    let (_, body) = get_from(app(), "/hidden").await;
    assert!(body.contains("<title>Hidden, hidden</title>"), "{body}");
    assert!(
        body.contains("<meta name=\"robots\" content=\"noindex, nofollow\">"),
        "{body}"
    );
    assert!(body.contains("content=\"summary\""), "{body}");

    let (status, body) = get_from(app(), "/nope").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(body.contains("<title>Not found | Stays</title>"), "{body}");

    // The URL of the site does not come from the request.
    let (_, _, body) = fetch(app(), "/", &[("host", "evil.example")]).await;
    assert!(!String::from_utf8_lossy(&body).contains("evil.example"));
}

#[tokio::test]
async fn hand_written_head_wins_over_metadata() {
    async fn page(_request: PageRequest) -> PageResult {
        let view = view! {
            <Head>
                <title>"By hand"</title>
                <link rel="alternate" hreflang="EN" href="https://example.com/by-hand"/>
                <link rel="alternate" type="application/rss+xml" hreflang="en" href="/feed"/>
            </Head>
            <p>"Text"</p>
        };
        PageResult::from(view).meta(
            Metadata::new("From metadata")
                .description("Kept.")
                .alternate("en", "/en"),
        )
    }
    let app = App::new().layout(document).route("/", page).site(site());
    let (_, body) = get_from(app, "/").await;
    assert_eq!(body.matches("<title>").count(), 1, "{body}");
    assert!(body.contains("<title>By hand</title>"), "{body}");
    assert!(body.contains("content=\"Kept.\""), "{body}");
    assert!(
        body.contains("href=\"https://example.com/by-hand\""),
        "{body}"
    );
    assert!(!body.contains("href=\"https://example.com/en\""), "{body}");
    // A feed has a type, so it stays next to the page of the same language.
    assert!(body.contains("href=\"/feed\""), "{body}");
}

#[tokio::test]
async fn metadata_without_a_site_writes_no_relative_urls() {
    async fn page(_request: PageRequest) -> PageResult {
        PageResult::from(view! { <p>"Text"</p> }).meta(
            Metadata::new("Title")
                .canonical("/a")
                .image("picture.png")
                .alternate("en", "//example.org/en")
                .alternate("de", "https://example.org/de"),
        )
    }
    let app = App::new().layout(document).route("/", page);
    let (_, body) = get_from(app, "/").await;
    assert!(body.contains("<title>Title</title>"), "{body}");
    for part in [
        "canonical",
        "og:url",
        "og:image",
        "picture",
        "hreflang=\"en\"",
    ] {
        assert!(!body.contains(part), "{part}: {body}");
    }
    assert!(body.contains("href=\"https://example.org/de\""), "{body}");

    // A document without `<head>` has no place for the metadata.
    let (status, body) = get_from(App::new().route("/", page), "/").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, "<!DOCTYPE html><p>Text</p>");
}

#[tokio::test]
async fn metadata_text_is_escaped() {
    async fn page(request: PageRequest) -> PageResult {
        let text = request.query("text").unwrap_or_default().to_owned();
        PageResult::from(view! { <p>"Text"</p> }).meta(
            Metadata::new(text.clone())
                .description(text.clone())
                .alternate(text.clone(), "/a")
                .canonical(format!("/{text}")),
        )
    }
    let app = App::new().layout(document).route("/", page).site(site());
    let path = "/?text=%22%3E%3C%2Ftitle%3E%3Cscript%3Ex%3C%2Fscript%3E";
    let (_, body) = get_from(app, path).await;
    assert!(!body.contains("<script"), "{body}");
    assert!(!body.contains("content=\"\">"), "{body}");
    assert_eq!(body.matches("</title>").count(), 1, "{body}");
}

#[tokio::test]
async fn site_that_is_not_indexable_says_noindex_everywhere() {
    let dir = std::env::temp_dir().join(format!("weave-it-noindex-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("the folder can be made");
    std::fs::write(dir.join("a.txt"), "a").expect("the file can be written");
    let app = |site: Site| {
        let api = axum::Router::new().route("/api", axum::routing::get(|| async { "api" }));
        App::new()
            .route("/", |_request: PageRequest| async {
                PageResult::from(view! { <p>"Home"</p> }).header("x-robots-tag", "all")
            })
            .merge(api)
            .public_dir(&dir)
            .site(site)
    };
    for path in ["/", "/nope", "/a.txt", "/api"] {
        let (_, headers, _) = send(app(site().indexable(false)), path).await;
        let values: Vec<_> = headers.get_all("x-robots-tag").iter().collect();
        assert_eq!(values, ["noindex, nofollow"], "{path}");
    }
    let (_, headers, _) = send(app(site()), "/a.txt").await;
    assert!(!headers.contains_key("x-robots-tag"));
    // The crawler may still fetch the pages, so that it sees the header.
    let hidden = site().indexable(false).robots(Robots::new());
    let (_, headers, body) = send(app(hidden), "/robots.txt").await;
    assert_eq!(body, "User-agent: *\nDisallow:\n");
    assert_eq!(
        text(&headers, "x-robots-tag".parse().expect("a header name")),
        "noindex, nofollow"
    );
    std::fs::remove_dir_all(&dir).expect("the folder can be removed");
}

/// An app with three static pages and one page with a parameter.
fn listed(sitemap: Sitemap) -> App {
    async fn page(_request: PageRequest) -> View {
        view! { <p>"Text"</p> }
    }
    App::new()
        .route("/", page)
        .route("/about", page)
        .route("/search", page)
        .route("/{city}", page)
        .site(site().sitemap(sitemap))
}

#[tokio::test]
async fn sitemap_lists_static_pages_and_entries() {
    async fn cities() -> Result<Vec<SitemapEntry>, String> {
        Ok(vec![
            SitemapEntry::new("/台北 a&b'c")
                .lastmod("2026-01-31")
                .alternate("en", "/en/taipei")
                .alternate("de", "https://example.org/taipei")
                .alternate("fr", "taipei"),
            SitemapEntry::new("/about").lastmod("2026-02-01"),
            SitemapEntry::new("/search"),
            SitemapEntry::new("https://evil.example/"),
            SitemapEntry::new("//evil.example/"),
            SitemapEntry::new(format!("/{}", "a".repeat(2_100))),
        ])
    }
    let app = || {
        listed(
            Sitemap::new()
                .static_pages()
                .exclude(&["/search"])
                .entries(cities),
        )
    };
    let (status, headers, body) = send(app(), "/sitemap.xml").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[CONTENT_TYPE], "application/xml; charset=utf-8");
    assert!(body.starts_with("<?xml "), "{body}");
    assert_eq!(body.matches("<url>").count(), 3, "{body}");
    for item in [
        "<url><loc>https://example.com/</loc></url>",
        "<url><loc>https://example.com/about</loc><lastmod>2026-02-01</lastmod></url>",
        "<loc>https://example.com/%E5%8F%B0%E5%8C%97%20a&amp;b&apos;c</loc>",
        "<xhtml:link rel=\"alternate\" hreflang=\"en\" href=\"https://example.com/en/taipei\"/>",
        "hreflang=\"de\" href=\"https://example.org/taipei\"",
    ] {
        assert!(body.contains(item), "{item}: {body}");
    }
    for part in ["search", "evil", "{city}", "hreflang=\"fr\"", "aaaa"] {
        assert!(!body.contains(part), "{part}: {body}");
    }
    let (_, one) = get_from(app(), "/sitemap.xml?page=1").await;
    assert_eq!(one, body);
    for path in [
        "/sitemap.xml?page=2",
        "/sitemap.xml?page=0",
        "/sitemap.xml?page=x",
    ] {
        let (status, _) = get_from(app(), path).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
    }
    // Without `static_pages`, only the entries are listed.
    let (_, body) = get_from(listed(Sitemap::new()), "/sitemap.xml").await;
    assert!(!body.contains("<url>"), "{body}");
}

#[tokio::test]
async fn large_sitemap_becomes_an_index() {
    async fn many() -> Result<Vec<SitemapEntry>, String> {
        Ok((0..50_001)
            .map(|n| SitemapEntry::new(format!("/p/{n}")))
            .collect())
    }
    let app = || listed(Sitemap::new().entries(many));
    let (_, body) = get_from(app(), "/sitemap.xml").await;
    assert!(body.contains("<sitemapindex "), "{body}");
    assert!(
        body.contains("<loc>https://example.com/sitemap.xml?page=2</loc>"),
        "{body}"
    );
    assert!(!body.contains("page=3"), "{body}");
    let (_, first) = get_from(app(), "/sitemap.xml?page=1").await;
    assert_eq!(first.matches("<url>").count(), 50_000);
    let (_, second) = get_from(app(), "/sitemap.xml?page=2").await;
    assert_eq!(second.matches("<url>").count(), 1);
    assert!(second.contains("/p/50000</loc>"), "{second}");
}

#[tokio::test]
async fn sitemap_error_does_not_leak() {
    async fn fails() -> Result<Vec<SitemapEntry>, String> {
        Err("secret detail".to_owned())
    }
    async fn panics() -> Result<Vec<SitemapEntry>, String> {
        let entries: Vec<SitemapEntry> = Vec::new();
        assert!(!entries.is_empty(), "secret panic");
        Ok(entries)
    }
    for sitemap in [
        Sitemap::new().entries(fails),
        Sitemap::new().entries(panics),
    ] {
        let (status, body) = get_from(listed(sitemap), "/sitemap.xml").await;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(body, "");
    }
}

#[tokio::test]
async fn robots_txt_has_the_rules_and_the_sitemap() {
    let robots = Robots::new()
        .disallow("/search")
        .allow("/search/help")
        .disallow("/a\nSitemap: https://evil.example/")
        .disallow("/a#b");
    let app = |site: Site| {
        App::new()
            .route("/{page}", |_request: PageRequest| async {
                PageResult::NotFound
            })
            .site(site)
    };
    let (status, headers, body) = send(
        app(site().robots(robots.clone()).sitemap(Sitemap::new())),
        "/robots.txt",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[CONTENT_TYPE], "text/plain; charset=utf-8");
    assert_eq!(
        body,
        "User-agent: *\nDisallow: /search\nAllow: /search/help\n\n\
         Sitemap: https://example.com/sitemap.xml\n"
    );
    let (_, body) = get_from(app(site().robots(robots)), "/robots.txt").await;
    assert!(!body.contains("Sitemap"), "{body}");
}

#[tokio::test]
async fn public_robots_txt_still_works_without_robots() {
    let dir = std::env::temp_dir().join(format!("weave-it-robots-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("the folder can be made");
    std::fs::write(dir.join("robots.txt"), "by hand\n").expect("the file can be written");
    let app = || App::new().public_dir(&dir).site(site());
    let (status, body) = get_from(app(), "/robots.txt").await;
    assert_eq!((status, body.as_str()), (StatusCode::OK, "by hand\n"));
    let (status, _) = get_from(app(), "/sitemap.xml").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    std::fs::remove_dir_all(&dir).expect("the folder can be removed");
}

#[tokio::test]
async fn guide_has_metadata_a_sitemap_and_robots_txt() {
    let (_, body) = get_from(guide(), "/").await;
    assert!(
        body.contains("<link rel=\"canonical\" href=\"https://example.com/\">"),
        "{body}"
    );
    let (_, body) = get_from(guide(), "/sitemap.xml").await;
    for path in ["/", "/docs", "/docs/intro", "/docs/routing/catch-all"] {
        let item = format!("<loc>https://example.com{path}</loc>");
        assert!(body.contains(&item), "{item}: {body}");
    }
    assert_eq!(body.matches("<url>").count(), 4, "{body}");
    let (_, body) = get_from(guide(), "/robots.txt").await;
    assert!(body.contains("Disallow: /search\n"), "{body}");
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

#[tokio::test]
async fn nested_layout_wraps_inside_the_root_layout() {
    let (status, body) = get_from(guide(), "/docs/intro").await;
    assert_eq!(status, StatusCode::OK);
    let root = body.find("<nav id=\"site-nav\">").expect("the root layout");
    let main = body.find("<main>").expect("the root layout");
    let docs = body.find("<div class=\"docs\">").expect("the docs layout");
    let page = body.find("<h1>Docs: ").expect("the page");
    assert!(root < main && main < docs && docs < page, "{body}");
    assert!(
        body.ends_with("</article></div></main></body></html>"),
        "{body}"
    );

    // A page outside the folder gets only the root layout.
    let (_, body) = get_from(guide(), "/").await;
    assert!(body.contains("<nav id=\"site-nav\">"), "{body}");
    assert!(!body.contains("<div class=\"docs\">"), "{body}");
    // The card brings its own styles (ADR 0023). No other page gets them.
    let class = body.split("<section class=\"").nth(1).expect("a card");
    let class = &class[..class.find('"').expect("the end of the class")];
    assert!(class.starts_with("card-"), "{body}");
    assert!(
        body.contains(&format!(".{class} {{ border: 1px solid #ccc;")),
        "{body}"
    );
    let (_, docs) = get_from(guide(), "/docs").await;
    assert!(!docs.contains("data-weave-css"), "{docs}");
    assert!(!body.contains("<script"), "{body}");
}

#[tokio::test]
async fn page_sets_the_head_of_the_document() {
    // The page wins over the docs layout, and the docs layout over the root.
    let (_, body) = get_from(guide(), "/docs/routing/catch-all").await;
    assert_eq!(body.matches("<title>").count(), 1, "{body}");
    assert!(
        body.contains("<title>routing/catch-all - Weave guide</title>"),
        "{body}"
    );
    let head = &body[..body.find("</head>").expect("the head")];
    for item in [
        "<meta charset=\"utf-8\">",
        &format!(
            "<link rel=\"stylesheet\" href=\"/style.{}.css\">",
            guide_style_hash()
        ),
        "<meta name=\"description\" content=\"The page routing/catch-all of the docs.\">",
        "<link rel=\"canonical\" href=\"/docs/routing/catch-all\">",
    ] {
        assert!(head.contains(item), "{item}: {body}");
    }

    // A page without its own title gets the title of the nearest layout.
    let (_, body) = get_from(guide(), "/docs").await;
    assert_eq!(body.matches("<title>").count(), 1, "{body}");
    assert!(body.contains("<title>Docs - Weave guide</title>"), "{body}");
    let (_, body) = get_from(guide(), "/").await;
    assert!(body.contains("<title>Weave guide</title>"), "{body}");
}

#[tokio::test]
async fn head_does_not_depend_on_its_place_in_a_layout() {
    // This layout has its `Head` after the page. The page still wins.
    fn layout(page: View) -> View {
        view! {
            <html lang="en">
                <head><title>"Site"</title></head>
                <body>
                    {page}
                    <Head>
                        <meta name="robots" content="index"/>
                        <meta name="description" content="site"/>
                    </Head>
                </body>
            </html>
        }
    }
    async fn page(_request: PageRequest) -> View {
        let data = r#"{"@type":"Hotel","name":"A </script> B"}"#;
        view! {
            <Head>
                <html lang="zh-Hant"/>
                <title>"Page"</title>
                <meta name="robots" content="noindex"/>
                <script type="application/ld+json">{data}</script>
            </Head>
            <p>"Text"</p>
        }
    }
    let app = App::new().layout(layout).route("/", page);
    let (_, body) = get_from(app, "/").await;
    assert_eq!(
        body,
        "<!DOCTYPE html><html lang=\"zh-Hant\"><head><title>Page</title>\
<meta name=\"robots\" content=\"noindex\"><meta name=\"description\" content=\"site\">\
<script type=\"application/ld+json\">{\"@type\":\"Hotel\",\"name\":\"A <\\/script> B\"}</script></head>\
<body><p>Text</p></body></html>"
    );
}

#[tokio::test]
async fn page_sets_response_headers() {
    async fn page(request: PageRequest) -> PageResult {
        let result = match request.param("kind") {
            Some("view") => PageResult::from(view! { <p>"Text"</p> }),
            Some("redirect") => PageResult::Redirect("/view".to_owned()),
            Some("error") => PageResult::Error("the secret reason".to_owned()),
            Some("bad") => {
                return PageResult::from(view! { <p>"Text"</p> }).header("x-note", "a\nb");
            }
            _ => PageResult::NotFound,
        };
        result
            .header("cache-control", "no-store")
            .header("set-cookie", "a=1")
            .header("set-cookie", "b=2")
            .header("content-type", "text/html; charset=big5")
    }
    let dir = std::env::temp_dir().join(format!("weave-it-headers-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("the folder can be made");
    std::fs::write(dir.join("file.txt"), "file").expect("the file can be written");
    let app = || App::new().route("/{kind}", page).public_dir(&dir);
    let cookies = |headers: &HeaderMap| -> Vec<String> {
        headers
            .get_all(SET_COOKIE)
            .iter()
            .map(|value| value.to_str().expect("the header is text").to_owned())
            .collect()
    };

    // A view, a redirect and the 404 page have the headers of the page.
    for (path, status) in [
        ("/view", StatusCode::OK),
        ("/redirect", StatusCode::SEE_OTHER),
        ("/nope", StatusCode::NOT_FOUND),
    ] {
        let (answer, headers, _) = send(app(), path).await;
        assert_eq!(answer, status, "{path}");
        assert_eq!(headers[CACHE_CONTROL], "no-store", "{path}");
        assert_eq!(cookies(&headers), ["a=1", "b=2"], "{path}");
    }
    // A header of the page replaces the header of the server.
    let (_, headers, _) = send(app(), "/view").await;
    let types: Vec<_> = headers.get_all(CONTENT_TYPE).iter().collect();
    assert_eq!(types, ["text/html; charset=big5"]);
    let (_, headers, _) = send(app(), "/redirect").await;
    assert_eq!(headers[LOCATION], "/view");

    // A static file and the error page do not have them.
    let (status, headers, body) = send(app(), "/file.txt").await;
    assert_eq!((status, body.as_str()), (StatusCode::OK, "file"));
    assert!(!headers.contains_key(CACHE_CONTROL) && cookies(&headers).is_empty());
    let (status, headers, body) = send(app(), "/error").await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert!(!headers.contains_key(CACHE_CONTROL) && cookies(&headers).is_empty());
    assert!(!body.contains("secret"), "{body}");

    // A value that is not valid in HTTP makes the page an error.
    let (status, headers, _) = send(app(), "/bad").await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert!(!headers.contains_key("x-note"));
    std::fs::remove_dir_all(&dir).expect("the folder can be removed");

    // The example: the search page is not kept by a cache, other pages say nothing.
    let (_, headers, _) = send(guide(), "/search?q=a").await;
    assert_eq!(headers[CACHE_CONTROL], "no-store");
    let (_, headers, _) = send(guide(), "/").await;
    assert!(!headers.contains_key(CACHE_CONTROL));
}

#[tokio::test]
async fn catch_all_gets_the_rest_of_the_path() {
    let (status, body) = get_from(guide(), "/docs/a/b").await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("<span id=\"doc-path\">a/b</span>"), "{body}");
    // The catch-all does not take the empty path: the index page does.
    let (status, body) = get_from(guide(), "/docs").await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("<h1>Docs</h1>"), "{body}");
    assert!(body.contains("<div class=\"docs\">"), "{body}");
}

#[tokio::test]
async fn public_file_is_served_and_guarded() {
    let (status, headers, body) = send(guide(), "/style.css").await;
    assert_eq!(status, StatusCode::OK);
    let content_type = headers[CONTENT_TYPE].to_str().expect("the header is text");
    assert!(content_type.starts_with("text/css"), "{content_type}");
    assert!(body.contains(".docs"), "{body}");
    let (status, body) = get_from(guide(), "/%2E%2E/Cargo.toml").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(!body.contains("[package]"), "{body}");
}

#[tokio::test]
async fn the_public_file_fallback_accepts_head_but_not_post() {
    let path = "/style.css";
    let (status, headers, body) = send(guide(), path).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains(".docs"));

    let request = Request::head(path).body(Body::empty()).unwrap();
    let response = guide().into_router().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()[CONTENT_TYPE], headers[CONTENT_TYPE]);
    assert_eq!(response.headers()[ETAG], headers[ETAG]);
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    assert!(bytes.is_empty());

    let (status, headers, body) = post(guide(), path, &[], "").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(!headers.contains_key(ETAG));
    assert!(body.contains("<h1>Page not found</h1>"), "{body}");
}

#[tokio::test]
async fn custom_not_found_page() {
    let (status, body) = get_from(guide(), "/nope").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(body.contains("<h1>Page not found</h1>"), "{body}");
    assert!(body.contains("<code>/nope</code>"), "{body}");
    assert!(body.contains("<nav id=\"site-nav\">"), "{body}");
}

#[tokio::test]
async fn error_page_hides_the_message() {
    let (status, body) = get_from(guide(), "/fail").await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert!(body.contains("<h1>Something went wrong</h1>"), "{body}");
    assert!(body.contains("<nav id=\"site-nav\">"), "{body}");
    assert!(!body.contains("notes file"), "{body}");
}

#[tokio::test]
async fn guide_redirect_query_and_island() {
    let (status, headers, _) = send(guide(), "/old").await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(headers[LOCATION], "/docs/intro");

    let (status, body) = get_from(guide(), "/search?q=lay").await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("<code id=\"query\">lay</code>"), "{body}");
    assert!(body.contains("data-name=\"Filter\""), "{body}");
    assert!(
        body.contains("&quot;initial&quot;:&quot;lay&quot;"),
        "{body}"
    );
    assert!(
        body.contains("<p id=\"matches\">1 of 6: Nested layouts</p>"),
        "{body}"
    );
    assert!(body.contains("/_weave/guide.js"), "{body}");
}

#[tokio::test]
async fn dev_mode_adds_the_reload_script() {
    let app = || hello::app().dev("b1");
    let (status, body) = get_from(app(), "/").await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        body.contains("new EventSource(\"/_weave/dev/events\")"),
        "{body}"
    );
    assert!(body.contains("const b=\"b1\";"), "{body}");
    assert!(body.ends_with("</script></body></html>"), "{body}");
    // The built-in 404 page gets the script too.
    let (status, body) = get_from(app(), "/nope").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(body.contains("/_weave/dev/events"), "{body}");
    // The build cannot end the script.
    let (_, body) = get_from(hello::app().dev("\"</script>"), "/").await;
    assert!(body.contains("const b=\"script\";"), "{body}");

    // The event stream does not end, so the test reads only the first part.
    let request = Request::builder()
        .uri("/_weave/dev/events")
        .body(Body::empty())
        .expect("the request is valid");
    let response = app()
        .into_router()
        .oneshot(request)
        .await
        .expect("the router does not fail");
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()[CONTENT_TYPE], "text/event-stream");
    let mut body = response.into_body();
    let frame = body
        .frame()
        .await
        .expect("the stream has a first part")
        .expect("the first part can be read");
    let data = frame.into_data().expect("the first part is data");
    assert_eq!(&data[..], b"retry: 300\ndata: b1\n\n");

    // Without the development mode there is no event stream.
    let (status, _) = get_from(hello::app(), "/_weave/dev/events").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn static_file_wins_when_the_page_is_not_found() {
    async fn city(request: PageRequest) -> PageResult {
        match request.param("city") {
            Some("taipei") => view! { <p>"Taipei"</p> }.into(),
            _ => PageResult::NotFound,
        }
    }
    async fn missing(_request: PageRequest) -> View {
        view! { <p>"No page"</p> }
    }
    let dir = std::env::temp_dir().join(format!("weave-it-root-param-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("the folder can be made");
    std::fs::write(dir.join("style.css"), "p{}").expect("the file can be written");
    std::fs::write(dir.join("taipei"), "file").expect("the file can be written");
    std::fs::write(dir.join(".secret"), "hidden").expect("the file can be written");
    let app = || {
        App::new()
            .route("/{city}", city)
            .not_found(missing)
            .public_dir(&dir)
    };
    // The route matches, the page has nothing, the file is sent.
    let (status, headers, body) = send(app(), "/style.css").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, "p{}");
    let content_type = headers[CONTENT_TYPE].to_str().expect("the header is text");
    assert!(content_type.starts_with("text/css"), "{content_type}");
    // A page that exists keeps its priority over a file with the same path.
    let (_, body) = get_from(app(), "/taipei").await;
    assert_eq!(body, "<!DOCTYPE html><p>Taipei</p>");
    // No page and no file, or a file the server does not send: the 404 page.
    for path in ["/nope", "/.secret", "/%2E%2E/style.css"] {
        let (status, body) = get_from(app(), path).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
        assert_eq!(body, "<!DOCTYPE html><p>No page</p>", "{path}");
    }
    std::fs::remove_dir_all(&dir).expect("the folder can be removed");
}

#[tokio::test]
async fn responses_are_compressed_when_the_request_accepts_it() {
    let accept = ACCEPT_ENCODING.as_str();
    let (_, _, plain) = fetch(guide(), "/style.css", &[]).await;
    // A page, a static file and the browser package path all go through the
    // same layer. Brotli wins when the request accepts both.
    for path in ["/docs/intro", "/style.css"] {
        let (status, headers, body) = fetch(guide(), path, &[(accept, "gzip, br")]).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        assert_eq!(text(&headers, CONTENT_ENCODING), "br", "{path}");
        assert!(text(&headers, VARY).contains("accept-encoding"), "{path}");
        assert!(!body.is_empty(), "{path}");
    }
    let (_, headers, body) = fetch(guide(), "/style.css", &[(accept, "gzip")]).await;
    assert_eq!(text(&headers, CONTENT_ENCODING), "gzip");
    // The gzip magic number, and fewer bytes than the file.
    assert_eq!(body[..2], [0x1f, 0x8b]);
    assert!(body.len() < plain.len(), "{} < {}", body.len(), plain.len());
    // Without `accept-encoding` the body is the file.
    let (_, headers, body) = fetch(guide(), "/style.css", &[]).await;
    assert!(!headers.contains_key(CONTENT_ENCODING));
    assert_eq!(body, plain);
}

#[tokio::test]
async fn compression_can_be_turned_off() {
    let request = [(ACCEPT_ENCODING.as_str(), "gzip, br")];
    for path in ["/docs/intro", "/style.css"] {
        let (status, headers, _) = fetch(guide().compression(false), path, &request).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        assert!(!headers.contains_key(CONTENT_ENCODING), "{path}");
        assert!(!headers.contains_key(VARY), "{path}");
    }
}

#[tokio::test]
async fn merged_routes_are_served_and_compressed() {
    fn app() -> App {
        let text = || async { "weave ".repeat(100) };
        let image = || async { ([(CONTENT_TYPE, "image/png")], "weave ".repeat(100)) };
        let routes = axum::Router::new()
            .route("/api/text", axum::routing::get(text))
            .route("/api/image", axum::routing::get(image));
        App::new()
            .route("/", |_request: PageRequest| async {
                view! { <p>"Home"</p> }
            })
            .merge(routes)
    }
    let request = [(ACCEPT_ENCODING.as_str(), "gzip")];
    let (status, headers, body) = fetch(app(), "/api/text", &request).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(text(&headers, CONTENT_ENCODING), "gzip");
    assert!(body.len() < 600, "{}", body.len());
    // An image is compressed already, so the server sends it as it is.
    let (status, headers, body) = fetch(app(), "/api/image", &request).await;
    assert_eq!(status, StatusCode::OK);
    assert!(!headers.contains_key(CONTENT_ENCODING));
    assert_eq!(body.len(), 600);
    // The pages of the app are still there.
    let (status, body) = get_from(app(), "/").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, "<!DOCTYPE html><p>Home</p>");
}

#[tokio::test]
async fn static_file_has_an_etag_and_answers_not_modified() {
    let none = IF_NONE_MATCH.as_str();
    let (status, headers, body) = fetch(guide(), "/style.css", &[]).await;
    assert_eq!(status, StatusCode::OK);
    let tag = text(&headers, ETAG).to_owned();
    assert!(tag.starts_with("W/\"") && tag.ends_with('"'), "{tag}");
    assert!(!body.is_empty());
    // The same tag: 304, no body, and the tag again.
    let strong = tag.trim_start_matches("W/").to_owned();
    let list = format!("\"other\", {tag}");
    for value in [tag.as_str(), strong.as_str(), list.as_str(), "*"] {
        let (status, headers, body) = fetch(guide(), "/style.css", &[(none, value)]).await;
        assert_eq!(status, StatusCode::NOT_MODIFIED, "{value}");
        assert_eq!(text(&headers, ETAG), tag, "{value}");
        assert!(body.is_empty(), "{value}");
    }
    // Another tag: the file.
    let (status, headers, again) = fetch(guide(), "/style.css", &[(none, "\"other\"")]).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(text(&headers, ETAG), tag);
    assert_eq!(again, body);
    // The tag is the same with compression, so the browser can use it.
    let request = [(ACCEPT_ENCODING.as_str(), "gzip")];
    let (_, headers, _) = fetch(guide(), "/style.css", &request).await;
    assert_eq!(text(&headers, CONTENT_ENCODING), "gzip");
    assert_eq!(text(&headers, ETAG), tag);
    // A page has no tag.
    let (_, headers, _) = fetch(guide(), "/docs/intro", &[]).await;
    assert!(!headers.contains_key(ETAG));
}

#[tokio::test]
async fn etag_changes_with_the_file_and_works_behind_a_root_parameter() {
    let dir = std::env::temp_dir().join(format!("weave-etag-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("_weave")).expect("the folder can be made");
    std::fs::write(dir.join("a.css"), "p{}").expect("the file can be written");
    std::fs::write(dir.join("_weave/app.js"), "let a;").expect("the file can be written");
    let app = || {
        App::new()
            .route("/{city}", |_request: PageRequest| async {
                PageResult::NotFound
            })
            .public_dir(&dir)
            .package_dir(dir.join("_weave"))
    };
    let none = IF_NONE_MATCH.as_str();
    let (_, headers, _) = fetch(app(), "/a.css", &[]).await;
    let first = text(&headers, ETAG).to_owned();
    assert!(!first.is_empty());
    let (status, _, _) = fetch(app(), "/a.css", &[(none, &first)]).await;
    assert_eq!(status, StatusCode::NOT_MODIFIED);
    // The browser package has a tag too.
    let (_, headers, _) = fetch(app(), "/_weave/app.js", &[]).await;
    let package = text(&headers, ETAG).to_owned();
    assert!(!package.is_empty());
    let (status, _, _) = fetch(app(), "/_weave/app.js", &[(none, &package)]).await;
    assert_eq!(status, StatusCode::NOT_MODIFIED);
    // Another content with another size: another tag, and the old tag gets the file.
    std::fs::write(dir.join("a.css"), "p{color:red}").expect("the file can be written");
    let (status, headers, body) = fetch(app(), "/a.css", &[(none, &first)]).await;
    assert_eq!(status, StatusCode::OK);
    assert_ne!(text(&headers, ETAG), first);
    assert_eq!(body, b"p{color:red}");
    // A folder is not a file.
    let (status, _, _) = fetch(app(), "/_weave", &[]).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    std::fs::remove_dir_all(&dir).expect("the folder can be removed");
}

#[test]
fn view_macro_has_no_lint_warnings() {
    fn link(href: &str) -> View {
        view! { <a href={href.to_owned()}>"x"</a> }
    }
    let on = true;
    let items = vec!["a".to_owned(), "b".to_owned()];
    let count = items.len();
    let view = view! {
        <p class={if on { "a" } else { "b" }}>{if on { "yes" } else { "no" }}</p>
        <p>{link("/x")}</p>
        <p>{format!("{count} items")}</p>
        <ul>{items.into_iter().map(|item| view! { <li>{item}</li> }).collect::<Vec<_>>()}</ul>
    };
    assert_eq!(
        weave::render(view).html,
        "<p class=\"a\">yes</p><p><a href=\"/x\">x</a></p><p>2 items</p><ul><li>a</li><li>b</li></ul>"
    );
}

#[test]
fn view_macro_reports_errors() {
    let cases = trybuild::TestCases::new();
    cases.compile_fail("tests/compile_fail/*.rs");
    let _generated = layout_request::check_generated_app_compiles(&cases);
    drop(cases);
}

/// The headers that every response has at the start.
const SECURITY_HEADERS: [(&str, &str); 3] = [
    ("x-content-type-options", "nosniff"),
    ("referrer-policy", "strict-origin-when-cross-origin"),
    ("x-frame-options", "SAMEORIGIN"),
];

fn value<'a>(headers: &'a HeaderMap, name: &str) -> &'a str {
    headers
        .get(name)
        .map_or("", |value| value.to_str().expect("the header is text"))
}

fn api() -> axum::Router {
    axum::Router::new().route("/api/ping", axum::routing::get(|| async { "pong" }))
}

#[tokio::test]
async fn every_response_has_the_security_headers() {
    for path in [
        "/",
        "/search",
        "/nothing",
        "/old",
        "/fail",
        "/style.css",
        "/api/ping",
    ] {
        let (_, headers, _) = send(guide().merge(api()), path).await;
        for (name, expected) in SECURITY_HEADERS {
            assert_eq!(value(&headers, name), expected, "{path} {name}");
        }
        assert_eq!(value(&headers, "strict-transport-security"), "", "{path}");
    }
}

#[tokio::test]
async fn a_header_of_the_response_wins_over_the_default() {
    let app = || {
        App::new()
            .route("/", |_: PageRequest| async {
                PageResult::from(view! { <p>"own"</p> }).header("referrer-policy", "no-referrer")
            })
            .merge(axum::Router::new().route(
                "/frame",
                axum::routing::get(|| async { ([("x-frame-options", "DENY")], "x") }),
            ))
    };
    let (_, headers, _) = send(app(), "/").await;
    assert_eq!(headers.get_all("referrer-policy").iter().count(), 1);
    assert_eq!(value(&headers, "referrer-policy"), "no-referrer");
    assert_eq!(value(&headers, "x-frame-options"), "SAMEORIGIN");
    let (_, headers, _) = send(app(), "/frame").await;
    assert_eq!(headers.get_all("x-frame-options").iter().count(), 1);
    assert_eq!(value(&headers, "x-frame-options"), "DENY");
}

#[tokio::test]
async fn security_headers_can_be_changed_and_turned_off() {
    let day = std::time::Duration::from_secs(86_400);
    let security = Security::new().allow_framing().hsts(day);
    let (_, headers, _) = send(hello::app().security(security), "/").await;
    assert_eq!(
        value(&headers, "strict-transport-security"),
        "max-age=86400"
    );
    assert_eq!(value(&headers, "x-frame-options"), "");
    assert_eq!(value(&headers, "x-content-type-options"), "nosniff");

    let (_, headers, _) = send(hello::app().security(Security::none()), "/").await;
    for (name, _) in SECURITY_HEADERS {
        assert_eq!(value(&headers, name), "", "{name}");
    }
}

/// The source expression of an inline text, as a browser computes it.
fn source_of(text: &str) -> String {
    use base64::Engine;
    use sha2::Digest;
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let digest = sha2::Sha256::digest(text);
    format!(
        "'sha256-{}'",
        base64::engine::general_purpose::STANDARD.encode(digest)
    )
}

/// The text of every `<tag>` of a page. A data block does not run.
fn inline<'a>(body: &'a str, tag: &str) -> Vec<&'a str> {
    let close = format!("</{tag}>");
    body.split(&format!("<{tag}"))
        .skip(1)
        .filter_map(|rest| {
            let (attributes, rest) = rest.split_once('>')?;
            let text = rest.split_once(&close)?.0;
            (!attributes.contains("ld+json") && !attributes.contains("src=")).then_some(text)
        })
        .collect()
}

/// The sources of one directive of a policy.
fn directive<'a>(policy: &'a str, name: &str) -> Vec<&'a str> {
    policy
        .split("; ")
        .map(|part| part.split(' '))
        .find_map(|mut words| (words.next() == Some(name)).then(|| words.collect()))
        .unwrap_or_default()
}

fn secured(app: App) -> App {
    app.security(Security::new().csp(Csp::new()))
}

async fn policy_of(app: App, path: &str) -> (String, String) {
    let (_, headers, body) = send(app, path).await;
    (value(&headers, "content-security-policy").to_owned(), body)
}

/// Every inline script and style of the page has its hash in the policy.
fn assert_covered(policy: &str, body: &str) {
    for (tag, name) in [("script", "script-src"), ("style", "style-src")] {
        let allowed = directive(policy, name);
        for text in inline(body, tag) {
            let source = source_of(text);
            assert!(allowed.contains(&source.as_str()), "{text}\n{policy}");
        }
    }
}

fn inline_app() -> App {
    App::new().route("/", |_: PageRequest| async {
        view! {
            <html>
                <head>
                    <style>"p > a { color: red }\r\nb { margin: 0 }"</style>
                    <script>"let a = \"</p>\";\r\nlet b = 1;"</script>
                    <script type="importmap">"{}"</script>
                    <script type="application/ld+json">"{}"</script>
                    <script src="/app.js"></script>
                </head>
                <body></body>
            </html>
        }
    })
}

#[tokio::test]
async fn csp_hashes_match_the_inline_scripts_and_styles() {
    let (policy, body) = policy_of(secured(inline_app()), "/").await;
    assert_eq!(inline(&body, "script").len(), 2, "{body}");
    assert_covered(&policy, &body);
    // Two scripts have a hash: not the data block and not the file.
    assert_eq!(directive(&policy, "script-src").len(), 3, "{policy}");
    assert_eq!(directive(&policy, "style-src").len(), 2, "{policy}");
    assert_eq!(directive(&policy, "style-src-attr"), ["'unsafe-inline'"]);

    let (policy, body) = policy_of(secured(hello::app()), "/greet/a").await;
    assert_covered(&policy, &body);
}

#[tokio::test]
async fn csp_covers_dev_mode_and_the_built_in_pages() {
    let app = || {
        secured(
            App::new()
                .route("/", |_: PageRequest| async {
                    view! { <p>"a"</p> }
                })
                .route("/fail", |_: PageRequest| async {
                    PageResult::Error("broken".to_owned())
                })
                .dev("build-1"),
        )
    };
    for path in ["/", "/nothing", "/fail"] {
        let (policy, body) = policy_of(app(), path).await;
        assert_eq!(inline(&body, "script").len(), 1, "{path} {body}");
        assert_covered(&policy, &body);
    }
}

// An answer to the form can bring the first island, so the page allows the
// loader. It does not write it: nothing is loaded before the swap.
#[tokio::test]
async fn csp_allows_a_late_loader_on_a_form_page_of_an_app_with_islands() {
    let (policy, body) = policy_of(secured(hello::app()), "/swap_start").await;
    assert!(!body.contains("<weave-island"), "{body}");
    assert!(!body.contains("<script type=\"module\">"), "{body}");
    assert!(directive(&policy, "script-src").contains(&"'wasm-unsafe-eval'"));
    let loader =
        "import init from \"/_weave/hello.js\";init({module_or_path:\"/_weave/hello_bg.wasm\"});";
    let hash = source_of(loader);
    assert!(
        directive(&policy, "script-src").contains(&hash.as_str()),
        "{policy}"
    );

    // Without the enhancement, or in an app without islands, nothing is added.
    let plain = secured(hello::app().enhance_forms(false));
    let (policy, _) = policy_of(plain, "/swap_start").await;
    assert!(!policy.contains("wasm"), "{policy}");
    let (policy, body) = policy_of(secured(todos::server::server()), "/").await;
    assert!(body.contains("<form"), "{body}");
    assert!(!policy.contains("wasm"), "{policy}");
}

#[tokio::test]
async fn csp_allows_wasm_only_where_there_are_islands() {
    let (policy, body) = policy_of(guide(), "/search").await;
    assert!(body.contains("<weave-island"), "{body}");
    assert_covered(&policy, &body);
    assert!(directive(&policy, "script-src").contains(&"'wasm-unsafe-eval'"));

    let (policy, body) = policy_of(guide(), "/").await;
    assert!(!body.contains("<weave-island"), "{body}");
    assert!(!policy.contains("wasm"), "{policy}");
}

#[tokio::test]
async fn a_csp_source_keeps_the_fallback() {
    let csp = Csp::new()
        .source("connect-src", "https://api.example.com")
        .source("frame-src", "https://frames.example.com")
        .source("script-src-elem", "https://cdn.example.com")
        .source("object-src", "https://objects.example.com")
        .source("style-src", "'unsafe-inline'")
        .source("img-src", "a; script-src *")
        .source("img-src", "two words");
    let app = inline_app().security(Security::new().csp(csp));
    let (policy, body) = policy_of(app, "/").await;
    assert_eq!(
        directive(&policy, "connect-src"),
        ["'self'", "https://api.example.com"]
    );
    assert_eq!(
        directive(&policy, "frame-src"),
        ["'self'", "https://frames.example.com"]
    );
    assert_eq!(
        directive(&policy, "object-src"),
        ["https://objects.example.com"]
    );
    assert_eq!(
        directive(&policy, "style-src"),
        ["'self'", "'unsafe-inline'"]
    );
    assert_eq!(directive(&policy, "img-src"), ["'self'", "data:"]);
    for text in inline(&body, "script") {
        let source = source_of(text);
        assert!(directive(&policy, "script-src-elem").contains(&source.as_str()));
    }

    let report = Security::new().allow_framing().csp(Csp::new());
    let (policy, _) = policy_of(hello::app().security(report), "/").await;
    assert!(!policy.contains("frame-ancestors"), "{policy}");

    let report = Security::new().csp(Csp::new().report_only());
    let (_, headers, _) = send(hello::app().security(report), "/").await;
    assert_eq!(value(&headers, "content-security-policy"), "");
    let policy = value(&headers, "content-security-policy-report-only");
    assert!(policy.starts_with("default-src 'self'"), "{policy}");
    assert!(!policy.contains("frame-ancestors"), "{policy}");
}

#[tokio::test]
async fn a_page_with_its_own_csp_gets_no_other() {
    let app = || {
        secured(
            App::new().route("/{header}", |request: PageRequest| async move {
                let name: &'static str = if request.param("header") == Some("report") {
                    "content-security-policy-report-only"
                } else {
                    "content-security-policy"
                };
                PageResult::from(view! { <p>"own"</p> }).header(name, "default-src 'none'")
            }),
        )
    };
    let (_, headers, _) = send(app(), "/enforce").await;
    assert_eq!(headers.get_all("content-security-policy").iter().count(), 1);
    assert_eq!(
        value(&headers, "content-security-policy"),
        "default-src 'none'"
    );
    let (_, headers, _) = send(app(), "/report").await;
    assert_eq!(value(&headers, "content-security-policy"), "");
    assert_eq!(
        value(&headers, "content-security-policy-report-only"),
        "default-src 'none'"
    );
}

#[tokio::test]
async fn csp_is_not_on_files_and_merged_routes() {
    for path in ["/style.css", "/api/ping", "/robots.txt", "/old"] {
        let (_, headers, _) = send(guide().merge(api()), path).await;
        assert_eq!(value(&headers, "content-security-policy"), "", "{path}");
    }
}

const SHORT: std::time::Duration = std::time::Duration::from_millis(50);

/// A page function that never finishes.
async fn stuck(_: PageRequest) -> PageResult {
    std::future::pending().await
}

#[tokio::test]
async fn a_slow_page_is_an_error() {
    let app = || App::new().route("/slow", stuck).timeout(SHORT);
    let (status, body) = get_from(app(), "/slow").await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert!(body.contains("500 Internal server error"), "{body}");
    assert!(!body.contains("in time"), "{body}");

    // The error page is still written when it needs no time of its own.
    let own = app().error(|_: PageRequest| async {
        view! { <p>"our error page"</p> }
    });
    let (_, body) = get_from(own, "/slow").await;
    assert!(body.contains("our error page"), "{body}");

    // An error page that is stuck too gives the built-in page.
    let (status, body) = get_from(app().error(stuck), "/slow").await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert!(body.contains("500 Internal server error"), "{body}");

    let (status, body) = get_from(app().not_found(stuck), "/nothing").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(body.contains("404 Not found"), "{body}");
}

#[tokio::test]
async fn a_slow_sitemap_function_is_an_error() {
    let sitemap = Sitemap::new().entries(std::future::pending::<Result<Vec<SitemapEntry>, String>>);
    let (status, body) = get_from(listed(sitemap).timeout(SHORT), "/sitemap.xml").await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(body, "");
}

#[derive(Clone)]
struct Greeting(&'static str);

#[tokio::test]
async fn state_is_readable_in_pages_and_error_pages() {
    fn say(request: &PageRequest) -> String {
        request
            .state::<Greeting>()
            .map_or("no state", |greeting| greeting.0)
            .to_owned()
    }
    let app = || {
        App::new()
            .state(Greeting("hello state"))
            .route("/", |request: PageRequest| async move {
                view! { <p>{say(&request)}</p> }
            })
            .route("/boom", |_: PageRequest| async move {
                PageResult::Error("boom".to_owned())
            })
            .not_found(|request: PageRequest| async move {
                view! { <p>"404: " {say(&request)}</p> }
            })
            .error(|request: PageRequest| async move {
                view! { <p>"500: " {say(&request)}</p> }
            })
    };
    let (status, body) = get_from(app(), "/").await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("<p>hello state</p>"), "{body}");
    let (status, body) = get_from(app(), "/missing").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(body.contains("404: hello state"), "{body}");
    let (status, body) = get_from(app(), "/boom").await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert!(body.contains("500: hello state"), "{body}");
    // A page that has no state of that type gets `None`.
    let (_, body) = get_from(
        App::new().route("/", |request: PageRequest| async move {
            view! { <p>{say(&request)}</p> }
        }),
        "/",
    )
    .await;
    assert!(body.contains("<p>no state</p>"), "{body}");
}

fn marked(app: App) -> App {
    use axum::response::Response;
    app.middleware(|router| {
        router.layer(axum::middleware::map_response(
            |mut response: Response| async move {
                response
                    .headers_mut()
                    .insert("x-middleware", "yes".parse().expect("a valid value"));
                response
            },
        ))
    })
}

#[tokio::test]
async fn middleware_covers_pages_files_404_and_405() {
    let api = axum::Router::new().route("/api", axum::routing::get(|| async { "ok" }));
    let app = || marked(guide().merge(api.clone()));
    for path in ["/", "/style.css", "/api", "/missing"] {
        let (_, headers, _) = send(app(), path).await;
        assert_eq!(
            text(&headers, "x-middleware".parse().unwrap()),
            "yes",
            "{path}"
        );
    }
    // A POST to a page without an action: the answer 405 has it too.
    let request = Request::builder()
        .method("POST")
        .uri("/")
        .body(Body::empty())
        .expect("the request is valid");
    let response = app()
        .into_router()
        .oneshot(request)
        .await
        .expect("an answer");
    assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(
        response.headers().get("x-middleware").map(|v| v.as_bytes()),
        Some(&b"yes"[..])
    );
}

#[derive(Clone)]
struct Marker(u32);

#[tokio::test]
async fn middleware_extension_reaches_the_page() {
    use axum::extract::Request as AxumRequest;
    use axum::middleware::Next;
    let app = App::new()
        .route("/", |request: PageRequest| async move {
            let number = request.extension::<Marker>().map_or(0, |marker| marker.0);
            view! { <p>"marker " {number.to_string()}</p> }
        })
        .middleware(|router| {
            router.layer(axum::middleware::from_fn(
                |mut request: AxumRequest, next: Next| async move {
                    request.extensions_mut().insert(Marker(7));
                    next.run(request).await
                },
            ))
        });
    let (_, body) = get_from(app, "/").await;
    assert!(body.contains("marker 7"), "{body}");
}

/// The `set-cookie` headers of a response, as text.
fn cookies(headers: &HeaderMap) -> Vec<&str> {
    headers
        .get_all(SET_COOKIE)
        .iter()
        .map(|value| value.to_str().expect("the header is text"))
        .collect()
}

#[tokio::test]
async fn cookie_defaults_and_attributes() {
    let app = App::new().route("/", |_: PageRequest| async move {
        PageResult::from(view! { <p>"x"</p> })
            .cookie(weave::Cookie::new("a", "1"))
            .cookie(
                weave::Cookie::new("b", "2")
                    .max_age(std::time::Duration::from_secs(60))
                    .path("/x")
                    .same_site(weave::SameSite::Strict)
                    .script_readable()
                    .not_secure(),
            )
            .cookie(weave::Cookie::remove("c"))
    });
    let (status, headers, _) = send(app, "/").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        cookies(&headers),
        [
            "a=1; Path=/; HttpOnly; Secure; SameSite=Lax",
            "b=2; Path=/x; Max-Age=60; SameSite=Strict",
            "c=; Path=/; Max-Age=0; Expires=Thu, 01 Jan 1970 00:00:00 GMT; HttpOnly; Secure; SameSite=Lax",
        ]
    );
}

#[tokio::test]
async fn cookie_round_trip_with_special_characters() {
    let value = "x; Path=/evil, y%+ü 世";
    let app = || {
        App::new()
            .route("/set", move |_: PageRequest| async move {
                PageResult::from(view! { <p>"x"</p> }).cookie(weave::Cookie::new("note", value))
            })
            .route("/get", |request: PageRequest| async move {
                let note = request.cookie("note").unwrap_or_default();
                view! { <p>{note}</p> }
            })
    };
    let (_, headers, _) = send(app(), "/set").await;
    let set = cookies(&headers);
    assert_eq!(set.len(), 1, "{set:?}");
    // The browser sends back the part before the first `;`.
    let sent = set[0].split(';').next().expect("a name and a value");
    assert!(!sent.contains(' '), "{sent}");
    let (_, _, body) = fetch(app(), "/get", &[("cookie", sent)]).await;
    let body = String::from_utf8(body).expect("UTF-8");
    let expected = weave_escape(value);
    assert!(body.contains(&format!("<p>{expected}</p>")), "{body}");
}

/// The text as the server writes it into a page.
fn weave_escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

#[tokio::test]
async fn an_invalid_cookie_is_a_page_error() {
    for cookie in [
        weave::Cookie::new("bad name", "x"),
        weave::Cookie::new("a", "x").path("/a;b"),
        weave::Cookie::new("a", "x").path("/a\tb"),
        weave::Cookie::new("a", "x")
            .same_site(weave::SameSite::None)
            .not_secure(),
    ] {
        let app = App::new().route("/", move |_: PageRequest| {
            let cookie = cookie.clone();
            async move { PageResult::from(view! { <p>"x"</p> }).cookie(cookie) }
        });
        let (status, headers, _) = send(app, "/").await;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
        assert!(cookies(&headers).is_empty());
    }
}

#[tokio::test]
async fn a_page_cookie_survives_the_404_page() {
    let app = App::new()
        .route("/", |_: PageRequest| async move {
            PageResult::NotFound.cookie(weave::Cookie::new("page", "1"))
        })
        .not_found(|_: PageRequest| async move {
            PageResult::from(view! { <p>"gone"</p> }).cookie(weave::Cookie::new("other", "2"))
        });
    let (status, headers, _) = send(app, "/").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let set = cookies(&headers);
    assert!(
        set.iter().any(|cookie| cookie.starts_with("other=2;")),
        "{set:?}"
    );
    assert!(
        set.iter().any(|cookie| cookie.starts_with("page=1;")),
        "{set:?}"
    );
}

#[tokio::test]
async fn a_non_ascii_cookie_does_not_hide_the_others() {
    let app = App::new().route("/", |request: PageRequest| async move {
        let b = request.cookie("b").unwrap_or_default();
        view! { <p>"b=" {b}</p> }
    });
    let request = Request::builder()
        .uri("/")
        .header(
            "cookie",
            axum::http::HeaderValue::from_bytes(b"a=\xff\xfe; b=2").expect("a valid value"),
        )
        .body(Body::empty())
        .expect("the request is valid");
    let response = app.into_router().oneshot(request).await.expect("an answer");
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("a body")
        .to_bytes();
    let body = String::from_utf8(bytes.to_vec()).expect("UTF-8");
    assert!(body.contains("b=2"), "{body}");
}

// ---- form actions and the cross-origin check ----

const FORM: (&str, &str) = ("content-type", "application/x-www-form-urlencoded");

/// A POST with headers and a body.
async fn post(
    app: App,
    path: &str,
    headers: &[(&str, &str)],
    body: &str,
) -> (StatusCode, HeaderMap, String) {
    post_body(app, path, headers, Body::from(body.to_owned())).await
}

async fn post_body(
    app: App,
    path: &str,
    headers: &[(&str, &str)],
    body: Body,
) -> (StatusCode, HeaderMap, String) {
    let mut builder = Request::builder().method("POST").uri(path);
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    let response = app
        .into_router()
        .oneshot(builder.body(body).expect("the request is valid"))
        .await
        .expect("the router does not fail");
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("the body can be read")
        .to_bytes();
    (
        status,
        headers,
        String::from_utf8_lossy(&bytes).into_owned(),
    )
}

/// A page with an action. A good name goes to `/done`; an empty one shows the
/// form again with status 422.
fn form_app() -> App {
    fn layout(page: View) -> View {
        view! { <main>{page}</main> }
    }
    async fn page(_: PageRequest) -> View {
        view! { <form method="post"><input name="name"></input></form> }
    }
    async fn action(request: PageRequest) -> PageResult {
        match request.form("name") {
            Some("missing") => PageResult::NotFound,
            Some(name) if !name.is_empty() => PageResult::Redirect("/done".to_owned()).permanent(),
            _ => PageResult::from(view! { <p>"name needed"</p> }).status(422),
        }
    }
    App::new()
        .page("/", page, &[layout])
        .action("/", action)
        .page(
            "/done",
            |_: PageRequest| async {
                view! { <p>"done"</p> }
            },
            &[],
        )
}

#[tokio::test]
async fn form_action_redirects_with_303() {
    let (status, headers, _) = post(form_app(), "/", &[FORM], "name=milk").await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(text(&headers, LOCATION), "/done");
}

#[tokio::test]
async fn an_action_redirect_is_never_308() {
    // `form_app` asks for `.permanent()`: a browser would post again after 308.
    let (status, _, _) = post(form_app(), "/", &[FORM], "name=milk").await;
    assert_ne!(status, StatusCode::PERMANENT_REDIRECT);
    // A GET redirect still honors it.
    let get = || {
        App::new().route("/", |_: PageRequest| async {
            PageResult::Redirect("/x".to_owned()).permanent()
        })
    };
    let (status, _) = get_from(get(), "/").await;
    assert_eq!(status, StatusCode::PERMANENT_REDIRECT);
}

#[tokio::test]
async fn an_action_not_found_does_not_serve_a_static_file() {
    let dir = std::env::temp_dir().join(format!("weave-action-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a folder");
    std::fs::write(dir.join("missing"), "a file").expect("a file");
    let app = || form_app().public_dir(&dir);
    // The same path with GET is a file; with POST it is the 404 page.
    let (status, body) = get_from(app(), "/missing").await;
    assert_eq!((status, body.as_str()), (StatusCode::OK, "a file"));
    let (status, _, body) = post(app(), "/", &[FORM], "name=missing").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(!body.contains("a file"), "{body}");
    std::fs::remove_dir_all(&dir).expect("the folder goes");
}

#[tokio::test]
async fn a_view_can_have_a_status() {
    let (status, headers, body) = post(form_app(), "/", &[FORM], "name=").await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(body.contains("name needed"), "{body}");
    assert_eq!(text(&headers, CACHE_CONTROL), "no-store");
    // A page view can have one too.
    let app = App::new().route("/", |_: PageRequest| async {
        PageResult::from(view! { <p>"gone"</p> }).status(410)
    });
    let (status, body) = get_from(app, "/").await;
    assert_eq!(status, StatusCode::GONE);
    assert_eq!(body, "<!DOCTYPE html><p>gone</p>");
}

#[tokio::test]
async fn a_status_that_makes_no_sense_is_an_error() {
    for code in [100, 204, 205, 304, 302, 600, 1000] {
        let app = App::new().route("/", move |_: PageRequest| async move {
            PageResult::from(view! { <p>"x"</p> }).status(code)
        });
        let (status, body) = get_from(app, "/").await;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR, "{code}");
        assert!(
            !body.contains("cannot be used"),
            "the message stays private: {body}"
        );
    }
}

#[tokio::test]
async fn wrong_content_type_is_415() {
    for headers in [
        vec![("content-type", "application/json")],
        vec![("content-type", "text/plain")],
        vec![("content-type", "multipart/mixed; boundary=x")],
        vec![],
    ] {
        let (status, _, _) = post(form_app(), "/", &headers, "name=milk").await;
        assert_eq!(status, StatusCode::UNSUPPORTED_MEDIA_TYPE, "{headers:?}");
    }
}

#[tokio::test]
async fn content_type_with_charset_is_accepted() {
    let headers = [(
        "content-type",
        "Application/X-WWW-Form-Urlencoded; charset=UTF-8",
    )];
    let (status, _, _) = post(form_app(), "/", &headers, "name=milk").await;
    assert_eq!(status, StatusCode::SEE_OTHER);
}

#[tokio::test]
async fn a_large_body_is_413() {
    let app = || form_app().body_limit(16);
    let (status, _, _) = post(app(), "/", &[FORM], "name=a-long-long-long-name").await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    let (status, _, _) = post(app(), "/", &[FORM], "name=milk").await;
    assert_eq!(status, StatusCode::SEE_OTHER);
}

#[tokio::test]
async fn a_slow_body_is_408() {
    let slow = Body::from_stream(futures_util::stream::pending::<
        Result<axum::body::Bytes, std::io::Error>,
    >());
    let app = form_app().timeout(std::time::Duration::from_millis(50));
    let (status, _, _) = post_body(app, "/", &[FORM], slow).await;
    assert_eq!(status, StatusCode::REQUEST_TIMEOUT);
}

#[tokio::test]
async fn a_page_without_an_action_answers_405_with_allow() {
    let (status, headers, _) = post(guide(), "/", &[FORM], "a=b").await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
    assert!(text(&headers, axum::http::header::ALLOW).contains("GET"));
}

#[tokio::test]
async fn form_gives_the_first_and_all_values() {
    let app = App::new()
        .route("/", |_: PageRequest| async {
            view! { <p></p> }
        })
        .action("/", |request: PageRequest| async move {
            let all = request.form_all("tag").join("|");
            let first = request.form("tag").unwrap_or("-").to_owned();
            let none = request.form("none").unwrap_or("-").to_owned();
            // `+` is a space, and `%C3%A9` is `é`.
            let word = request.form("word").unwrap_or("-").to_owned();
            view! { <p>{format!("{first} {all} {none} {word}")}</p> }
        });
    let body = "tag=a&tag=b&tag=c&word=a+b%C3%A9";
    let (status, _, body) = post(app, "/", &[FORM], body).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, "<!DOCTYPE html><p>a a|b|c - a bé</p>");
}

#[tokio::test]
async fn an_action_view_has_layouts_csp_and_no_store() {
    let app = form_app().security(Security::new().csp(Csp::new().source("script-src", "'self'")));
    let (status, headers, body) = post(app, "/", &[FORM], "name=").await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(body.contains("<main><p>name needed</p></main>"), "{body}");
    assert!(
        text(&headers, axum::http::header::CONTENT_SECURITY_POLICY).contains("script-src"),
        "{headers:?}"
    );
    assert_eq!(text(&headers, CACHE_CONTROL), "no-store");
}

#[tokio::test]
async fn an_action_can_set_its_own_cache_control() {
    let app = App::new()
        .route("/", |_: PageRequest| async {
            view! { <p></p> }
        })
        .action("/", |_: PageRequest| async {
            PageResult::from(view! { <p>"x"</p> }).header("cache-control", "max-age=5")
        });
    let (_, headers, _) = post(app, "/", &[FORM], "").await;
    assert_eq!(text(&headers, CACHE_CONTROL), "max-age=5");
}

fn cross() -> App {
    form_app().site(Site::new("https://example.com").expect("a valid origin"))
}

#[tokio::test]
async fn cross_origin_post_is_refused() {
    for headers in [
        vec![
            FORM,
            ("origin", "https://evil.example"),
            ("host", "example.com"),
        ],
        vec![FORM, ("sec-fetch-site", "cross-site")],
        vec![FORM, ("sec-fetch-site", "same-site")],
        vec![
            FORM,
            ("origin", "https://evil.example"),
            ("sec-fetch-site", "cross-site"),
        ],
    ] {
        let (status, _, body) = post(cross(), "/", &headers, "name=milk").await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{headers:?}");
        assert!(!body.contains("milk"), "{body}");
    }
}

#[tokio::test]
async fn same_origin_post_is_allowed() {
    for headers in [
        vec![FORM, ("origin", "https://example.com")],
        vec![
            FORM,
            ("origin", "http://127.0.0.1:3000"),
            ("host", "127.0.0.1:3000"),
        ],
        vec![FORM, ("sec-fetch-site", "same-origin")],
        vec![FORM, ("sec-fetch-site", "none")],
        // A client that is not a browser sends neither header.
        vec![FORM],
    ] {
        let (status, _, _) = post(cross(), "/", &headers, "name=milk").await;
        assert_eq!(status, StatusCode::SEE_OTHER, "{headers:?}");
    }
}

#[tokio::test]
async fn trusted_origins_are_normalized() {
    let app = || {
        form_app().security(
            Security::new()
                .trust_origin("HTTPS://Shop.Example.com:443")
                .trust_origin("http://localhost:8080/"),
        )
    };
    for origin in ["https://shop.example.com", "http://localhost:8080"] {
        let headers = [FORM, ("origin", origin), ("sec-fetch-site", "cross-site")];
        let (status, _, _) = post(app(), "/", &headers, "name=milk").await;
        assert_eq!(status, StatusCode::SEE_OTHER, "{origin}");
    }
    let headers = [FORM, ("origin", "https://shop.example.com:8443")];
    let (status, _, _) = post(app(), "/", &headers, "name=milk").await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn null_and_unreadable_origin_is_refused() {
    let (status, _, _) = post(cross(), "/", &[FORM, ("origin", "null")], "name=milk").await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let request = Request::builder()
        .method("POST")
        .uri("/")
        .header("content-type", FORM.1)
        .header(
            "origin",
            axum::http::HeaderValue::from_bytes(b"https://\xff").unwrap(),
        )
        .body(Body::from("name=milk"))
        .expect("the request is valid");
    let response = cross()
        .into_router()
        .oneshot(request)
        .await
        .expect("an answer");
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    let request = Request::builder()
        .method("POST")
        .uri("/")
        .header("content-type", FORM.1)
        .header(
            "sec-fetch-site",
            axum::http::HeaderValue::from_bytes(b"\xff").unwrap(),
        )
        .body(Body::from("name=milk"))
        .expect("the request is valid");
    let response = cross()
        .into_router()
        .oneshot(request)
        .await
        .expect("an answer");
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn origin_check_can_be_turned_off() {
    let app = form_app().security(Security::new().no_origin_check());
    let headers = [
        FORM,
        ("origin", "https://evil.example"),
        ("sec-fetch-site", "cross-site"),
    ];
    let (status, _, _) = post(app, "/", &headers, "name=milk").await;
    assert_eq!(status, StatusCode::SEE_OTHER);
}

#[tokio::test]
async fn origin_check_stays_on_with_security_none() {
    let app = form_app().security(Security::none());
    let headers = [
        FORM,
        ("origin", "https://evil.example"),
        ("sec-fetch-site", "cross-site"),
    ];
    let (status, _, _) = post(app, "/", &headers, "name=milk").await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn merged_routes_are_not_checked() {
    let api = axum::Router::new().route("/api", axum::routing::post(|| async { "ok" }));
    let app = form_app().merge(api);
    let headers = [
        ("origin", "https://evil.example"),
        ("sec-fetch-site", "cross-site"),
    ];
    let (status, _, body) = post(app, "/api", &headers, "").await;
    assert_eq!((status, body.as_str()), (StatusCode::OK, "ok"));
}

// ---- the example app `todos` ----

#[tokio::test]
async fn todos_add_an_item_without_javascript() {
    // One app is one list: the state lives in the app.
    let router = todos::server::server().into_router();
    let site = ("origin", "http://127.0.0.1:3000");
    let host = ("host", "127.0.0.1:3000");
    let post = |item: &str| {
        Request::builder()
            .method("POST")
            .uri("/")
            .header(FORM.0, FORM.1)
            .header(site.0, site.1)
            .header(host.0, host.1)
            .body(Body::from(format!("item={item}")))
            .expect("the request is valid")
    };
    async fn read(response: axum::response::Response) -> (StatusCode, HeaderMap, String) {
        let (parts, body) = response.into_parts();
        let bytes = body.collect().await.expect("a body").to_bytes();
        (
            parts.status,
            parts.headers,
            String::from_utf8_lossy(&bytes).into_owned(),
        )
    }

    let response = router
        .clone()
        .oneshot(post("buy+milk"))
        .await
        .expect("an answer");
    let (status, headers, _) = read(response).await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(text(&headers, LOCATION), "/");
    let flash = text(&headers, SET_COOKIE)
        .split(';')
        .next()
        .expect("a cookie")
        .to_owned();
    assert_eq!(flash, "flash=added");

    // The next page shows the item and the notice, and takes the cookie away.
    let get = Request::builder()
        .uri("/")
        .header("cookie", &flash)
        .body(Body::empty())
        .expect("the request is valid");
    let (status, headers, body) = read(router.clone().oneshot(get).await.expect("an answer")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("<li>buy milk</li>"), "{body}");
    assert!(body.contains("Added."), "{body}");
    assert!(body.contains("window.__weaveForms"), "{body}");
    assert!(
        text(&headers, SET_COOKIE).contains("Max-Age=0"),
        "{headers:?}"
    );

    // A reload without the cookie has no notice, and the item stays.
    let get = Request::builder()
        .uri("/")
        .body(Body::empty())
        .expect("a request");
    let (_, headers, body) = read(router.oneshot(get).await.expect("an answer")).await;
    assert!(body.contains("<li>buy milk</li>"), "{body}");
    assert!(!body.contains("Added."), "{body}");
    assert!(headers.get(SET_COOKIE).is_none());
}

#[tokio::test]
async fn todos_refuse_an_empty_item_with_422() {
    let app = || todos::server::server();
    for body in ["item=", "item=+++", ""] {
        let (status, headers, page) = post(app(), "/", &[FORM], body).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body:?}");
        assert!(page.contains("Type an item first."), "{page}");
        assert_eq!(text(&headers, CACHE_CONTROL), "no-store");
        assert!(headers.get(SET_COOKIE).is_none());
    }
    // The form keeps what the user typed, and escapes it.
    let long = "x".repeat(101);
    let (status, _, page) = post(app(), "/", &[FORM], &format!("item={long}")).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(page.contains("The item is too long."), "{page}");
    let (status, _, page) = post(app(), "/", &[FORM], "item=%3Cb%3E").await;
    assert_eq!(status, StatusCode::SEE_OTHER, "{page}");
    // The CSP is on, hashes weave's enhancement script, and does not allow unsafe-inline in script-src.
    let (_, headers, _) = post(app(), "/", &[FORM], "item=").await;
    let csp = text(&headers, axum::http::header::CONTENT_SECURITY_POLICY);
    assert!(csp.contains("form-action 'self'"), "{csp}");
    assert!(csp.contains("script-src 'self' 'sha256-"), "{csp}");
    let script_src = csp
        .split(';')
        .map(str::trim)
        .find(|d| d.starts_with("script-src "))
        .expect("script-src directive");
    assert!(!script_src.contains("'unsafe-inline'"), "{script_src}");
}

// ---- base_path and base_path_nested ----

#[tokio::test]
async fn base_path_prefixes_assets_dev_meta_redirects_and_href() {
    let app = || {
        hello::app()
            .base_path("/spec-platform/")
            .dev("build1")
            .security(Security::new().csp(Csp::new()))
            .route("/links", |req: PageRequest| async move {
                let bp = req.base_path().to_owned();
                let root = req.href("/");
                let item = req.href("/tasks/1?tab=2");
                let ext = req.href("https://example.com/a");
                view! {
                    <html>
                        <head><title>"Links"</title></head>
                        <body>
                            <p id="bp">{bp}</p>
                            <a id="root" href=root>"Root"</a>
                            <a id="item" href=item>"Item"</a>
                            <a id="ext" href=ext>"Ext"</a>
                        </body>
                    </html>
                }
            })
            .route("/go", |_: PageRequest| async {
                PageResult::Redirect("/done".to_owned())
            })
            .route("/go-root", |_: PageRequest| async {
                PageResult::Redirect("/".to_owned())
            })
            .route("/go-ext", |_: PageRequest| async {
                PageResult::ExternalRedirect("https://example.com/out".to_owned())
            })
    };

    // Server routes stay at `/`, while emitted asset/dev/meta URLs carry `/spec-platform`.
    let (status, headers, body) = send(app(), "/counter").await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        body.contains("<meta name=\"weave-base-path\" content=\"/spec-platform\">"),
        "{body}"
    );
    assert!(
        body.contains(
            "import init from \"/spec-platform/_weave/hello.js\";init({module_or_path:\"/spec-platform/_weave/hello_bg.wasm\"});"
        ),
        "{body}"
    );
    assert!(
        body.contains("new EventSource(\"/spec-platform/_weave/dev/events\")"),
        "{body}"
    );
    let csp = text(&headers, axum::http::header::CONTENT_SECURITY_POLICY);
    assert!(csp.contains("script-src 'self' 'sha256-"), "{csp}");
    assert!(csp.contains("'wasm-unsafe-eval'"), "{csp}");

    // `PageRequest::base_path` and `PageRequest::href`.
    let (status, _, body) = send(app(), "/links").await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("<p id=\"bp\">/spec-platform</p>"), "{body}");
    assert!(body.contains("href=\"/spec-platform/\""), "{body}");
    assert!(
        body.contains("href=\"/spec-platform/tasks/1?tab=2\""),
        "{body}"
    );
    assert!(body.contains("href=\"https://example.com/a\""), "{body}");

    // Site-internal redirects prepend base_path; external redirects do not.
    let (status, headers, _) = send(app(), "/go").await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(text(&headers, LOCATION), "/spec-platform/done");

    let (status, headers, _) = send(app(), "/go-root").await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(text(&headers, LOCATION), "/spec-platform/");

    let (status, headers, _) = send(app(), "/go-ext").await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(text(&headers, LOCATION), "https://example.com/out");
}

#[tokio::test]
async fn base_path_nested_serves_routes_actions_and_assets_under_prefix() {
    let app = || {
        todos::server::server()
            .base_path_nested("/todos-app/")
            .dev("dev1")
    };

    // Unprefixed root is 404 (still gets security headers).
    let (status, headers, _) = send(app(), "/").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(
        text(&headers, axum::http::header::X_CONTENT_TYPE_OPTIONS),
        "nosniff"
    );

    // Prefixed root (both with and without trailing slash) serves the page and emits `<meta name="weave-base-path">`.
    for path in ["/todos-app", "/todos-app/"] {
        let (status, _, body) = send(app(), path).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        assert!(
            body.contains("<meta name=\"weave-base-path\" content=\"/todos-app\">"),
            "{body}"
        );
        assert!(body.contains("<h1>Todos</h1>"), "{body}");
    }

    // Static file works under the nested prefix.
    let (status, _, css) = send(app(), "/todos-app/style.css").await;
    assert_eq!(status, StatusCode::OK);
    assert!(!css.is_empty());

    // Action POST under the nested prefix enforces origin check and redirects with prefix.
    let (status, headers, _) = post(
        app(),
        "/todos-app/",
        &[
            FORM,
            ("origin", "http://127.0.0.1:3000"),
            ("host", "127.0.0.1:3000"),
        ],
        "item=Bread",
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(text(&headers, LOCATION), "/todos-app/");

    // Cross-origin POST is still refused under nested base_path.
    let (status, _, _) = post(
        app(),
        "/todos-app/",
        &[
            FORM,
            ("origin", "https://evil.example"),
            ("sec-fetch-site", "cross-site"),
        ],
        "item=Bad",
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // Server function also works under the nested prefix.
    let (status, _, body) = post(
        app(),
        "/todos-app/_weave/fn/list_todos",
        &[("content-type", "application/json")],
        "{}",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, "[]");
}

// ---- #[server] server functions ----

const JSON: (&str, &str) = ("content-type", "application/json");

#[derive(Clone)]
struct UserId(String);

#[weave::server]
async fn echo_with_req(
    req: PageRequest,
    prefix: String,
    count: u32,
) -> Result<String, weave::ServerFnError> {
    let state = req
        .state::<String>()
        .cloned()
        .unwrap_or_else(|| "none".to_owned());
    let ext = req
        .extension::<UserId>()
        .map(|u| u.0.clone())
        .unwrap_or_else(|| "anon".to_owned());
    let cookie = req
        .cookie("session")
        .unwrap_or_else(|| "no-cookie".to_owned());
    let base = req.base_path().to_owned();
    Ok(format!("{prefix}:{count}:{state}:{ext}:{cookie}:{base}"))
}

#[weave::server(path = "/_weave/fn/custom_add")]
async fn custom_add(a: i32, b: i32) -> Result<i32, weave::ServerFnError> {
    if a < 0 || b < 0 {
        return Err(weave::ServerFnError::unprocessable(
            "operands must be non-negative",
        ));
    }
    Ok(a + b)
}

#[tokio::test]
async fn server_fn_receives_state_extension_cookie_and_base_path() {
    let app = App::new()
        .base_path("/app")
        .state("db-ok".to_owned())
        .server_fn(__weave_server_fn_echo_with_req())
        .middleware(|router| {
            router.layer(axum::middleware::from_fn(
                |mut req: axum::extract::Request, next: axum::middleware::Next| async move {
                    req.extensions_mut().insert(UserId("alice".to_owned()));
                    next.run(req).await
                },
            ))
        });

    let (status, headers, body) = post(
        app,
        "/_weave/fn/echo_with_req",
        &[
            JSON,
            ("cookie", "session=tok123"),
            ("origin", "http://localhost:3000"),
            ("host", "localhost:3000"),
        ],
        r#"{"prefix":"hi","count":3}"#,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(text(&headers, CONTENT_TYPE), "application/json");
    assert_eq!(text(&headers, CACHE_CONTROL), "no-store");
    assert_eq!(
        text(&headers, axum::http::header::X_CONTENT_TYPE_OPTIONS),
        "nosniff"
    );
    assert_eq!(body, "\"hi:3:db-ok:alice:tok123:/app\"");
}

#[tokio::test]
async fn an_empty_request_uses_default_arguments_and_an_unencodable_result_returns_json() {
    use std::collections::BTreeMap;

    let route = weave::ServerFnRoute::new(
        "/_weave/fn/pairs",
        |_, args: BTreeMap<String, u32>| async move {
            if !args.is_empty() {
                return Err(weave::ServerFnError::bad_request(
                    "expected an empty object",
                ));
            }
            // A tuple cannot be a JSON object key.
            Ok(BTreeMap::from([((1, 2), "entry")]))
        },
    );
    let path = route.path();
    assert_eq!(path, "/_weave/fn/pairs");
    let (status, headers, body) = post(App::new().server_fn(route), path, &[JSON], "").await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(text(&headers, CACHE_CONTROL), "no-store");
    assert_eq!(text(&headers, CONTENT_TYPE), "application/json");
    let err: weave::ServerFnError = serde_json::from_str(&body).unwrap();
    assert_eq!(err.status(), 500);
    assert!(
        err.message()
            .contains("failed to encode server function response")
    );
}

#[tokio::test]
async fn server_fn_enforces_origin_content_type_body_limit_and_errors() {
    let app = || {
        App::new()
            .body_limit(64)
            .server_fn(__weave_server_fn_custom_add())
    };

    // Success
    let (status, _, body) = post(app(), "/_weave/fn/custom_add", &[JSON], r#"{"a":2,"b":5}"#).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, "7");

    // Domain error with custom status
    let (status, _, body) =
        post(app(), "/_weave/fn/custom_add", &[JSON], r#"{"a":-1,"b":5}"#).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let err: weave::ServerFnError = serde_json::from_str(&body).expect("json error");
    assert_eq!(err.status(), 422);
    assert_eq!(err.message(), "operands must be non-negative");

    // Cross-origin refused with 403
    let (status, _, _) = post(
        app(),
        "/_weave/fn/custom_add",
        &[
            JSON,
            ("origin", "https://evil.example"),
            ("sec-fetch-site", "cross-site"),
        ],
        r#"{"a":1,"b":2}"#,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // Wrong content-type -> 415
    let (status, _, _) = post(app(), "/_weave/fn/custom_add", &[FORM], "a=1&b=2").await;
    assert_eq!(status, StatusCode::UNSUPPORTED_MEDIA_TYPE);

    // Invalid JSON -> 400
    let (status, _, _) = post(app(), "/_weave/fn/custom_add", &[JSON], r#"{"a":"nope"}"#).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Oversized body -> 413
    let big = format!(r#"{{"a":1,"b":2,"pad":"{}"}}"#, "x".repeat(100));
    let (status, _, _) = post(app(), "/_weave/fn/custom_add", &[JSON], &big).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
}

#[tokio::test]
async fn todos_auto_registers_discovered_server_fns() {
    let router = todos::server::server().into_router();
    let req = |path: &str, body: &str| {
        Request::builder()
            .method("POST")
            .uri(path)
            .header("content-type", "application/json")
            .header("origin", "http://127.0.0.1:3000")
            .header("host", "127.0.0.1:3000")
            .body(Body::from(body.to_owned()))
            .expect("valid request")
    };

    let response = router
        .clone()
        .oneshot(req("/_weave/fn/add_todo", r#"{"item":"Eggs"}"#))
        .await
        .expect("response");
    assert_eq!(response.status(), StatusCode::OK);
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(String::from_utf8_lossy(&bytes), r#"["Eggs"]"#);

    let response = router
        .oneshot(req("/_weave/fn/list_todos", "{}"))
        .await
        .expect("response");
    assert_eq!(response.status(), StatusCode::OK);
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(String::from_utf8_lossy(&bytes), r#"["Eggs"]"#);
}

// ---- progressive form enhancement ----

#[tokio::test]
async fn a_post_form_with_an_island_keeps_the_loader_in_both_submission_modes() {
    use hello::islands::counter::{Counter, CounterProps};

    for enhance in [false, true] {
        let app = App::new()
            .package("hello")
            .enhance_forms(enhance)
            .route("/edit", |_| async {
                view! {
                    <html><body><main>
                        <form method="post"><button>"Save"</button></form>
                        <Counter initial=0/>
                    </main></body></html>
                }
            });
        let (status, body) = get_from(app, "/edit").await;
        assert_eq!(status, StatusCode::OK);
        assert!(body.contains("<weave-island"));
        assert_eq!(body.matches("/_weave/hello.js").count(), 1);
        assert_eq!(body.contains("window.__weaveForms"), enhance);
    }
}

#[tokio::test]
async fn enhance_forms_only_injects_script_for_standard_post_forms() {
    let app = App::new()
        .route("/post", |_: PageRequest| async {
            view! { <html><head></head><body><main><form method="post"><button>"Go"</button></form></main></body></html> }
        })
        .route("/get", |_: PageRequest| async {
            view! { <html><head></head><body><main><form method="get"><button>"Go"</button></form></main></body></html> }
        })
        .route("/opt-out", |_: PageRequest| async {
            view! { <html><head></head><body><main><form method="post" data-weave-reload="true"><button>"Go"</button></form></main></body></html> }
        });

    let (_, body) = get_from(app, "/post").await;
    assert!(body.contains("window.__weaveForms"), "{body}");

    let app_get = App::new().route("/get", |_: PageRequest| async {
        view! { <html><head></head><body><main><form method="get"><button>"Go"</button></form></main></body></html> }
    });
    let (_, body) = get_from(app_get, "/get").await;
    assert!(!body.contains("<script"), "{body}");

    let app_opt_out = App::new().route("/opt-out", |_: PageRequest| async {
        view! { <html><head></head><body><main><form method="post" data-weave-reload="true"><button>"Go"</button></form></main></body></html> }
    });
    let (_, body) = get_from(app_opt_out, "/opt-out").await;
    assert!(!body.contains("<script"), "{body}");

    let app_disabled = App::new()
        .enhance_forms(false)
        .route("/post", |_: PageRequest| async {
            view! { <html><head></head><body><main><form method="post"><button>"Go"</button></form></main></body></html> }
        });
    let (_, body) = get_from(app_disabled, "/post").await;
    assert!(!body.contains("<script"), "{body}");
}

#[tokio::test]
async fn a_post_form_with_two_islands_uses_one_loader_in_both_submission_modes() {
    use hello::islands::counter::{Counter, CounterProps};

    for enhance in [false, true] {
        let app = App::new()
            .package("hello")
            .enhance_forms(enhance)
            .route("/edit", |_| async {
                view! {
                    <html><body><main>
                        <form method="post"><button>"Save"</button></form>
                        <Counter initial=0/>
                        <Counter initial=1/>
                    </main></body></html>
                }
            });
        let (status, body) = get_from(app, "/edit").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body.matches("<weave-island").count(), 2);
        assert_eq!(body.matches("/_weave/hello.js").count(), 1);
        assert_eq!(body.contains("window.__weaveForms"), enhance);
    }
}

#[test]
fn subpath_url_helpers_normalize_and_join_base_path() {
    assert_eq!(weave::normalize_base_path(""), "");
    assert_eq!(weave::normalize_base_path("/"), "");
    assert_eq!(weave::normalize_base_path("///"), "");
    assert_eq!(weave::normalize_base_path("tw/springs"), "/tw/springs");
    assert_eq!(weave::normalize_base_path("/tw/springs/"), "/tw/springs");
    assert_eq!(
        weave::normalize_base_path("  /tw/springs/  "),
        "/tw/springs"
    );

    assert_eq!(
        weave::join_base_path("/tw/springs", "/guanziling"),
        "/tw/springs/guanziling"
    );
    assert_eq!(
        weave::join_base_path("/tw/springs/", "/guanziling"),
        "/tw/springs/guanziling"
    );
    assert_eq!(weave::join_base_path("/tw/springs", "/"), "/tw/springs/");
    assert_eq!(weave::join_base_path("/tw/springs/", "/"), "/tw/springs/");
    assert_eq!(weave::join_base_path("/tw/springs", ""), "/tw/springs");
    assert_eq!(weave::join_base_path("", "/"), "/");
    assert_eq!(weave::join_base_path("", ""), "");
    assert_eq!(weave::join_base_path("", "/guanziling"), "/guanziling");
    assert_eq!(
        weave::join_base_path("/tw/springs", "/guanziling?lang=en#map"),
        "/tw/springs/guanziling?lang=en#map"
    );
    assert_eq!(
        weave::join_base_path("/tw/springs", "https://example.com/a"),
        "https://example.com/a"
    );
    assert_eq!(
        weave::join_base_path("/tw/springs", "//other.example/x"),
        "//other.example/x"
    );
    assert_eq!(weave::join_base_path("/tw/springs", "#section"), "#section");
    assert_eq!(weave::join_base_path("/tw/springs", "?tab=1"), "?tab=1");
}

#[tokio::test]
async fn metadata_json_ld_emits_escaped_scripts_in_order() {
    async fn page(_request: PageRequest) -> PageResult {
        PageResult::from(view! { <p>"Springs"</p> }).meta(
            Metadata::new("Guanziling")
                .json_ld(r#"{"@context":"https://schema.org","@type":"WebSite","name":"First"}"#)
                .json_ld(
                    r#"{"@context":"https://schema.org","@type":"Article","name":"</script><script>alert(1)</script>"}"#,
                ),
        )
    }
    let app = App::new().layout(document).route("/", page);
    let (status, body) = get_from(app, "/").await;
    assert_eq!(status, StatusCode::OK);

    let first = r#"<script type="application/ld+json">{"@context":"https://schema.org","@type":"WebSite","name":"First"}</script>"#;
    let second = r#"<script type="application/ld+json">{"@context":"https://schema.org","@type":"Article","name":"\u003c/script>\u003cscript>alert(1)\u003c/script>"}</script>"#;

    let first_pos = body.find(first).expect("first JSON-LD script missing");
    let second_pos = body.find(second).expect("second JSON-LD script missing");
    assert!(
        first_pos < second_pos,
        "JSON-LD scripts out of order: {body}"
    );
    assert!(
        !body.contains("<script>alert(1)</script>"),
        "raw </script> injection must be escaped: {body}"
    );
}

#[tokio::test]
async fn metadata_verification_emits_non_empty_tokens_and_ignores_blank() {
    async fn page(_request: PageRequest) -> PageResult {
        PageResult::from(view! { <p>"Verify"</p> }).meta(
            Metadata::new("Home")
                .verification("google-site-verification", "google-token-123")
                .verification("msvalidate.01", "bing-token-456")
                .verification("empty-token", "")
                .verification("whitespace-token", "   \t\n  ")
                .verification("   ", "ignored-empty-name"),
        )
    }
    let app = App::new().layout(document).route("/", page);
    let (status, body) = get_from(app, "/").await;
    assert_eq!(status, StatusCode::OK);

    assert!(
        body.contains(r#"<meta name="google-site-verification" content="google-token-123">"#),
        "{body}"
    );
    assert!(
        body.contains(r#"<meta name="msvalidate.01" content="bing-token-456">"#),
        "{body}"
    );
    assert!(!body.contains("empty-token"), "{body}");
    assert!(!body.contains("whitespace-token"), "{body}");
    assert!(!body.contains("ignored-empty-name"), "{body}");
}
