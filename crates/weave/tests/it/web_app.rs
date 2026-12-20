//! `App::web_app`: the web manifest, the icons and the elements of `<head>`
//! (ADR 0025).

use std::fs;
use std::process::Command;

use axum::body::Body;
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE, ETAG, IF_NONE_MATCH};
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use tower::ServiceExt;
use weave::{App, Csp, Display, Head, HeadProps, Security, View, WebApp, view};

use crate::static_export::{Temp, names};

/// A PNG of this size: the signature, `IHDR` and `IEND`. Weave reads no pixels.
fn png(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    bytes.extend(width.to_be_bytes());
    bytes.extend(height.to_be_bytes());
    bytes.extend([8, 6, 0, 0, 0, 0, 0, 0, 0]);
    bytes.extend(b"\0\0\0\0IEND\xae\x42\x60\x82");
    bytes
}

const SVG: &str =
    "<?xml version=\"1.0\"?>\n<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 1 1\"/>";

fn write(temp: &Temp, path: &str, bytes: &[u8]) {
    let path = temp.join(path);
    fs::create_dir_all(path.parent().expect("a parent")).expect("the folder");
    fs::write(path, bytes).expect("the file");
}

/// A `public` folder with every icon of [`web_app`].
fn icons(name: &str) -> Temp {
    let temp = Temp::new(name);
    for (file, size) in [("a192", 192), ("a512", 512), ("mask", 512), ("apple", 180)] {
        write(&temp, &format!("public/{file}.png"), &png(size, size));
    }
    temp
}

fn web_app() -> WebApp {
    WebApp::new("Example Tasks")
        .theme_color("#2456a6")
        .background_color("#fff")
        .icon("/a192.png")
        .icon("/a512.png")
        .maskable_icon("/mask.png")
        .apple_touch_icon("/apple.png")
}

fn layout(page: View) -> View {
    view! {
        <html lang="en">
            <head><meta charset="utf-8"/><title>"Site"</title></head>
            <body>{page}</body>
        </html>
    }
}

async fn page() -> View {
    view! { <h1>"Home"</h1> }
}

fn app(temp: &Temp, web_app: WebApp) -> App {
    App::new()
        .layout(layout)
        .route("/", |_| page())
        .public_dir(temp.join("public"))
        .web_app(web_app)
}

struct Answer {
    status: StatusCode,
    headers: axum::http::HeaderMap,
    body: String,
}

impl Answer {
    fn header(&self, name: axum::http::HeaderName) -> &str {
        self.headers
            .get(name)
            .map_or("", |value| value.to_str().expect("text"))
    }

    fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap_or_else(|error| panic!("{error}: {}", self.body))
    }
}

async fn send(app: App, path: &str, request: &[(&str, &str)]) -> Answer {
    let mut builder = Request::builder().uri(path);
    for (name, value) in request {
        builder = builder.header(*name, *value);
    }
    let response = app
        .into_router()
        .oneshot(builder.body(Body::empty()).expect("a request"))
        .await
        .expect("the router does not fail");
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = response.into_body().collect().await.expect("a body");
    Answer {
        status,
        headers,
        body: String::from_utf8_lossy(&bytes.to_bytes()).into_owned(),
    }
}

async fn manifest(app: App) -> Value {
    let answer = send(app, "/manifest.webmanifest", &[]).await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
    answer.json()
}

async fn html(app: App) -> String {
    send(app, "/", &[]).await.body
}

fn hashed(name: &str, extension: &str, bytes: &[u8]) -> String {
    let hash: String = Sha256::digest(bytes)[..8]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("{name}.{hash}.{extension}")
}

/// The `src` of each icon of a manifest.
fn sources(manifest: &Value) -> Vec<String> {
    manifest["icons"].as_array().map_or_else(Vec::new, |icons| {
        icons
            .iter()
            .map(|icon| icon["src"].as_str().expect("src").to_owned())
            .collect()
    })
}

async fn problems(temp: &Temp, app: App) -> Vec<String> {
    let out = temp.join("out");
    let error = app.export(&out).await.expect_err("the export must stop");
    assert!(!out.exists(), "nothing is written");
    error.problems().to_vec()
}

#[tokio::test]
async fn the_manifest_has_what_the_app_gives() {
    let temp = icons("manifest");
    let value = manifest(app(&temp, web_app())).await;
    let icon = |name: &str, size: &str, purpose: &str, pixels: u32| {
        json!({
            "src": format!("/{}", hashed(name, "png", &png(pixels, pixels))),
            "sizes": size,
            "type": "image/png",
            "purpose": purpose,
        })
    };
    assert_eq!(
        value,
        json!({
            "name": "Example Tasks",
            "id": "/",
            "scope": "/",
            "start_url": "/",
            "display": "standalone",
            "theme_color": "#2456a6",
            "background_color": "#fff",
            "icons": [
                icon("a192", "192x192", "any", 192),
                icon("a512", "512x512", "any", 512),
                icon("mask", "512x512", "maskable", 512),
            ],
        })
    );
}

#[tokio::test]
async fn the_other_fields_and_hostile_text_stay_text() {
    let temp = icons("fields");
    let name = "A \"quoted\" \\ </script>\n name";
    let value = manifest(app(
        &temp,
        WebApp::new(name)
            .short_name("A & B")
            .description("<b>")
            .start_url("/inbox/all?from=home")
            .display(Display::MinimalUi)
            .lang("zh-Hant"),
    ))
    .await;
    assert_eq!(value["name"], name);
    assert_eq!(value["short_name"], "A & B");
    assert_eq!(value["description"], "<b>");
    assert_eq!(value["start_url"], "/inbox/all?from=home");
    assert_eq!(value["id"], "/");
    assert_eq!(value["scope"], "/");
    assert_eq!(value["display"], "minimal-ui");
    assert_eq!(value["lang"], "zh-Hant");
    assert!(value.get("theme_color").is_none(), "{value}");
}

#[tokio::test]
async fn an_svg_icon_has_the_size_any() {
    let temp = icons("svg");
    write(&temp, "public/logo.svg", SVG.as_bytes());
    let value = manifest(app(&temp, web_app().icon("/logo.svg"))).await;
    let svg = &value["icons"][3];
    assert_eq!(svg["sizes"], "any", "{value}");
    assert_eq!(svg["type"], "image/svg+xml");
}

#[tokio::test]
async fn the_manifest_has_its_headers_and_answers_304() {
    let temp = icons("headers");
    let first = send(app(&temp, web_app()), "/manifest.webmanifest", &[]).await;
    assert_eq!(first.header(CONTENT_TYPE), "application/manifest+json");
    assert_eq!(first.header(CACHE_CONTROL), "no-cache");
    let tag = first.header(ETAG).to_owned();
    assert!(tag.starts_with("W/\""), "{tag}");
    let again = send(
        app(&temp, web_app()),
        "/manifest.webmanifest",
        &[("if-none-match", &tag)],
    )
    .await;
    assert_eq!(again.status, StatusCode::NOT_MODIFIED);
    assert_eq!(again.body, "");
    assert_eq!(again.header(ETAG), tag);
    let other = send(
        app(&temp, web_app().short_name("other")),
        "/manifest.webmanifest",
        &[(IF_NONE_MATCH.as_str(), &tag)],
    )
    .await;
    assert_eq!(other.status, StatusCode::OK);
}

#[tokio::test]
async fn the_head_has_the_elements() {
    let temp = icons("head");
    let body = html(app(&temp, web_app())).await;
    let apple = hashed("apple", "png", &png(180, 180));
    for element in [
        "<link rel=\"manifest\" href=\"/manifest.webmanifest\">".to_owned(),
        "<meta name=\"theme-color\" content=\"#2456a6\">".to_owned(),
        format!("<link rel=\"apple-touch-icon\" href=\"/{apple}\">"),
    ] {
        let head = body.split("</head>").next().expect("a head");
        assert!(head.contains(&element), "{element}: {body}");
    }
    assert!(!body.contains("rel=\"icon\""), "{body}");
}

#[tokio::test]
async fn a_dark_color_gives_two_elements() {
    let temp = icons("dark");
    let body = html(app(&temp, web_app().theme_color_dark("#10141c"))).await;
    for (color, scheme) in [("#2456a6", "light"), ("#10141c", "dark")] {
        let element = format!(
            "<meta name=\"theme-color\" content=\"{color}\" media=\"(prefers-color-scheme: {scheme})\">"
        );
        assert!(body.contains(&element), "{element}: {body}");
    }
    let value = manifest(app(&temp, web_app().theme_color_dark("#10141c"))).await;
    assert_eq!(value["theme_color"], "#2456a6");

    // Only a dark color: one element, for the dark scheme.
    let body = html(app(&temp, WebApp::new("A").theme_color_dark("#000"))).await;
    assert_eq!(body.matches("theme-color").count(), 1, "{body}");
    assert!(body.contains("(prefers-color-scheme: dark)"), "{body}");
}

fn own_layout(page: View) -> View {
    view! {
        <html lang="en">
            <head>
                <meta charset="utf-8"/>
                <meta name="Theme-Color" content="#111111"/>
                <link rel="Manifest" href="/own.webmanifest"/>
            </head>
            <body>{page}</body>
        </html>
    }
}

#[tokio::test]
async fn an_element_of_the_layout_wins() {
    let temp = icons("layout-wins");
    let app = App::new()
        .layout(own_layout)
        .route("/", |_| page())
        .public_dir(temp.join("public"))
        .web_app(web_app().theme_color_dark("#10141c"));
    let body = html(app).await;
    assert!(body.contains("content=\"#111111\""), "{body}");
    assert!(body.contains("href=\"/own.webmanifest\""), "{body}");
    assert!(!body.contains("#2456a6"), "{body}");
    assert!(!body.contains("#10141c"), "{body}");
    assert!(!body.contains("href=\"/manifest.webmanifest\""), "{body}");
    assert!(body.contains("rel=\"apple-touch-icon\""), "{body}");
}

#[tokio::test]
async fn a_head_of_the_page_wins() {
    let temp = icons("page-wins");
    let app = app(&temp, web_app()).route("/own", |_| async {
        view! {
            <Head>
                <meta name="theme-color" content="#222222"/>
                <link rel="manifest" href="/page.webmanifest"/>
                <link rel="apple-touch-icon" href="/page.png"/>
            </Head>
            <h1>"Own"</h1>
        }
    });
    let body = send(app, "/own", &[]).await.body;
    for rel in [
        "rel=\"manifest\"",
        "rel=\"apple-touch-icon\"",
        "theme-color",
    ] {
        assert_eq!(body.matches(rel).count(), 1, "{rel}: {body}");
    }
    assert!(body.contains("#222222"), "{body}");
    assert!(body.contains("/page.webmanifest"), "{body}");
    assert!(body.contains("/page.png"), "{body}");
}

#[tokio::test]
async fn a_document_without_head_gets_nothing() {
    async fn bare() -> View {
        view! { <p>"bare"</p> }
    }
    let temp = icons("no-head");
    let app = App::new()
        .route("/", |_| bare())
        .public_dir(temp.join("public"))
        .web_app(web_app());
    assert_eq!(html(app).await, "<!DOCTYPE html><p>bare</p>");
}

#[tokio::test]
async fn the_urls_have_the_base_path() {
    let temp = icons("base");
    let under = || app(&temp, web_app().start_url("/inbox")).base_path("/app");
    let value = manifest(under()).await;
    assert_eq!(value["id"], "/app/");
    assert_eq!(value["scope"], "/app/");
    assert_eq!(value["start_url"], "/app/inbox");
    let icon = format!("/app/{}", hashed("a192", "png", &png(192, 192)));
    assert_eq!(sources(&value)[0], icon);
    let body = html(under()).await;
    assert!(
        body.contains("href=\"/app/manifest.webmanifest\""),
        "{body}"
    );
    assert!(body.contains("href=\"/app/apple."), "{body}");

    let nested = app(&temp, web_app()).base_path_nested("/app");
    let answer = send(nested, "/app/manifest.webmanifest", &[]).await;
    assert_eq!(answer.status, StatusCode::OK);
    assert_eq!(answer.json()["start_url"], "/app/");
}

#[tokio::test]
async fn the_development_mode_has_the_plain_names() {
    let temp = icons("dev");
    let value = manifest(app(&temp, web_app()).dev("1")).await;
    assert_eq!(sources(&value), ["/a192.png", "/a512.png", "/mask.png"]);
    let body = html(app(&temp, web_app()).dev("1")).await;
    assert!(body.contains("href=\"/apple.png\""), "{body}");
}

#[tokio::test]
async fn the_default_policy_lets_the_manifest_and_the_icons_load() {
    let temp = icons("csp");
    let app = app(&temp, web_app()).security(Security::new().csp(Csp::new()));
    let answer = send(app, "/", &[]).await;
    let policy = answer.header(axum::http::header::CONTENT_SECURITY_POLICY);
    // `manifest-src` comes from `default-src`, and the icons are of this origin.
    assert!(policy.contains("default-src 'self'"), "{policy}");
    assert!(policy.contains("img-src 'self' data:"), "{policy}");
    assert!(!policy.contains("manifest-src"), "{policy}");
    assert!(answer.body.contains("rel=\"manifest\""), "{}", answer.body);
}

#[tokio::test]
async fn a_file_of_public_wins() {
    let temp = icons("file-wins");
    write(&temp, "public/manifest.webmanifest", b"{\"name\":\"own\"}");
    let answer = send(app(&temp, web_app()), "/manifest.webmanifest", &[]).await;
    assert_eq!(answer.body, "{\"name\":\"own\"}");
    assert!(
        html(app(&temp, web_app()))
            .await
            .contains("rel=\"manifest\"")
    );

    let out = temp.join("out");
    app(&temp, web_app())
        .export(&out)
        .await
        .expect("the export");
    assert_eq!(temp.read("out/manifest.webmanifest"), "{\"name\":\"own\"}");
}

#[tokio::test]
async fn a_static_export_writes_the_manifest_and_the_hashed_icons() {
    let temp = icons("export");
    let out = temp.join("out");
    app(&temp, web_app())
        .base_path("/app")
        .export(&out)
        .await
        .expect("the export");
    let written = names(&out);
    for (name, size) in [("a192", 192), ("a512", 512), ("mask", 512), ("apple", 180)] {
        let file = hashed(name, "png", &png(size, size));
        assert!(written.contains(&file), "{file}: {written:?}");
    }
    let value: Value = serde_json::from_str(&temp.read("out/manifest.webmanifest")).expect("JSON");
    assert_eq!(value["start_url"], "/app/");
    assert!(
        temp.read("out/index.html")
            .contains("href=\"/app/manifest.webmanifest\"")
    );
}

/// One app with one thing wrong: the export says it, and the server leaves it
/// out.
async fn refused(name: &str, file: &str, bytes: &[u8], said: &str) {
    let temp = icons(name);
    write(&temp, &format!("public/{file}"), bytes);
    let web_app = || web_app().icon(format!("/{file}"));
    let found = problems(&temp, app(&temp, web_app())).await;
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains(&format!("/{file}")), "{found:?}");
    assert!(found[0].contains(said), "{said}: {found:?}");
    assert_eq!(sources(&manifest(app(&temp, web_app())).await).len(), 3);
}

#[tokio::test]
async fn a_wrong_type_is_reported() {
    let good = png(48, 48);
    refused("gif", "x.gif", b"GIF89a", ".png or .svg").await;
    refused("upper", "x.PNG", &good, ".png or .svg").await;
    refused("text-png", "x.png", b"not an image at all, no", "not a PNG").await;
    refused("svg-png", "x.png", SVG.as_bytes(), "not a PNG").await;
    refused("png-svg", "x.svg", &good, "not an SVG").await;
    refused("html-svg", "x.svg", b"<html><p>", "not an SVG").await;
    let inside = b"<!DOCTYPE html><html><svg></svg></html>";
    refused("svg-inside", "x.svg", inside, "not an SVG").await;
    let late = format!("<!--{}-->{SVG}", " ".repeat(5000));
    refused("late-svg", "x.svg", late.as_bytes(), "not an SVG").await;
}

#[tokio::test]
async fn a_broken_or_odd_png_is_reported() {
    let good = png(48, 48);
    // Long enough for both chunks, but the last one is gone.
    let mut middle = good.clone();
    middle.splice(33..33, [0; 100]);
    refused("tail", "x.png", &middle[..120], "not a complete PNG").await;
    refused(
        "cut",
        "x.png",
        &good[..good.len() - 1],
        "not a complete PNG",
    )
    .await;
    refused("zero", "x.png", &png(0, 0), "not a complete PNG").await;
    let mut chunk = good.clone();
    chunk[12..16].copy_from_slice(b"IDAT");
    refused("chunk", "x.png", &chunk, "not a complete PNG").await;
    refused("wide", "x.png", &png(192, 100), "not square").await;
    refused("huge", "x.png", &png(u32::MAX, 1), "not square").await;
}

#[tokio::test]
async fn every_cut_of_a_png_is_refused_without_a_panic() {
    let temp = icons("every-cut");
    let good = png(48, 48);
    for length in 0..good.len() {
        write(&temp, "public/x.png", &good[..length]);
        let value = manifest(app(&temp, web_app().icon("/x.png"))).await;
        assert_eq!(sources(&value).len(), 3, "{length} bytes: {value}");
    }
}

#[tokio::test]
async fn an_icon_that_is_not_a_public_file_is_reported() {
    let temp = icons("not-public");
    write(&temp, "secret.png", &png(48, 48));
    write(&temp, "public/.hidden.png", &png(48, 48));
    fs::create_dir(temp.join("public/folder.png")).expect("a folder");
    // A browser reads what follows `?` or `#` as no part of the name.
    #[cfg(unix)]
    for file in ["public/q?.png", "public/h#.png"] {
        write(&temp, file, &png(48, 48));
    }
    let paths = [
        "/missing.png",
        "/../secret.png",
        "/%2e%2e/secret.png",
        "/.hidden.png",
        "/folder.png",
        "a192.png",
        "//example.com/a.png",
        "https://example.com/a.png",
        "/a192.png?v=1",
        "/q?.png",
        "/h#.png",
    ];
    let web_app = || {
        paths
            .iter()
            .fold(web_app(), |web_app, path| web_app.icon(*path))
    };
    let found = problems(&temp, app(&temp, web_app())).await;
    assert_eq!(found.len(), paths.len(), "{found:?}");
    for path in paths {
        assert!(
            found.iter().any(|problem| problem.contains(path)),
            "{path}: {found:?}"
        );
    }
    assert_eq!(sources(&manifest(app(&temp, web_app())).await).len(), 3);
}

#[tokio::test]
async fn the_sizes_that_an_app_needs_are_reported() {
    let temp = icons("needed");
    write(&temp, "public/big.png", &png(1024, 1024));
    write(&temp, "public/more.png", &png(600, 600));
    // A larger icon, a maskable one and an SVG do not count.
    write(&temp, "public/logo.svg", SVG.as_bytes());
    let web_app = WebApp::new("A")
        .icon("/big.png")
        .icon("/more.png")
        .icon("/logo.svg")
        .maskable_icon("/a192.png")
        .maskable_icon("/a512.png");
    let found = problems(&temp, app(&temp, web_app)).await;
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(
        found.iter().any(|one| one.contains("192 x 192")),
        "{found:?}"
    );
    assert!(
        found.iter().any(|one| one.contains("512 x 512")),
        "{found:?}"
    );
}

#[tokio::test]
async fn an_apple_touch_icon_of_another_size_or_type_is_reported_and_left_out() {
    for path in ["/a192.png", "/logo.svg"] {
        let temp = icons(&format!("apple{}", path.replace('/', "-")));
        write(&temp, "public/logo.svg", SVG.as_bytes());
        let web_app = || web_app().apple_touch_icon(path);
        let found = problems(&temp, app(&temp, web_app())).await;
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("180 x 180"), "{found:?}");
        let body = html(app(&temp, web_app())).await;
        assert!(!body.contains("apple-touch-icon"), "{body}");
    }
}

#[tokio::test]
async fn a_bad_color_name_or_start_url_is_reported_and_left_out() {
    let temp = icons("values");
    let web_app = || {
        web_app()
            .theme_color("red")
            .theme_color_dark("#12345")
            .background_color("#ggg")
            .start_url("//example.com")
    };
    let found = problems(&temp, app(&temp, web_app())).await;
    assert_eq!(found.len(), 4, "{found:?}");
    for said in ["\"red\"", "\"#12345\"", "\"#ggg\"", "//example.com"] {
        assert!(
            found.iter().any(|one| one.contains(said)),
            "{said}: {found:?}"
        );
    }
    let value = manifest(app(&temp, web_app())).await;
    assert!(value.get("theme_color").is_none(), "{value}");
    assert!(value.get("background_color").is_none(), "{value}");
    assert_eq!(value["start_url"], "/");
    assert!(!html(app(&temp, web_app())).await.contains("theme-color"));

    for color in ["#abc", "#abcd", "#A1B2C3", "#a1b2c3d4"] {
        let value = manifest(app(&temp, self::web_app().theme_color(color))).await;
        assert_eq!(value["theme_color"], color);
    }
    for name in ["", "  "] {
        let temp = icons(&format!("name{}", name.len()));
        let found = problems(
            &temp,
            app(&temp, WebApp::new(name).icon("/a192.png").icon("/a512.png")),
        )
        .await;
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("name is empty"), "{found:?}");
    }
}

/// The child of the next test: it only builds the router, twice asked.
#[tokio::test]
async fn child_that_builds_a_router_with_problems() {
    if std::env::var_os("WEAVE_WEB_APP_CHILD").is_none() {
        return;
    }
    let temp = icons("child");
    let router = app(&temp, web_app().icon("/missing.png").theme_color("red")).into_router();
    for _ in 0..2 {
        let request = Request::get("/").body(Body::empty()).expect("a request");
        router.clone().oneshot(request).await.expect("a response");
    }
}

#[test]
fn a_server_writes_each_problem_once_at_the_start() {
    let mut command = Command::new(std::env::current_exe().expect("this program"));
    let output = command
        .args([
            "web_app::child_that_builds_a_router_with_problems",
            "--exact",
            "--nocapture",
        ])
        .env("WEAVE_WEB_APP_CHILD", "1")
        .output()
        .expect("the child runs");
    assert!(output.status.success(), "{output:?}");
    let errors = String::from_utf8_lossy(&output.stderr);
    for said in ["/missing.png", "\"red\""] {
        assert_eq!(errors.matches(said).count(), 1, "{said}: {errors}");
    }
}

const LIGHT: &str = "(prefers-color-scheme: light)";
const DARK: &str = "(prefers-color-scheme: dark)";

fn theme(color: &str, media: &str) -> String {
    format!("<meta name=\"theme-color\" content=\"{color}\" media=\"{media}\">")
}

fn pair_layout(page: View) -> View {
    view! {
        <html lang="en">
            <head>
                <meta charset="utf-8"/>
                <meta name="theme-color" content="#111111" media="(prefers-color-scheme: light)"/>
                <meta name="theme-color" content="#222222" media="(prefers-color-scheme: dark)"/>
            </head>
            <body>{page}</body>
        </html>
    }
}

fn inner_layout(page: View) -> View {
    view! {
        <Head>
            <meta name="theme-color" content="#333333" media="(prefers-color-scheme: light)"/>
            <meta name="theme-color" content="#444444" media="(prefers-color-scheme: dark)"/>
        </Head>
        {page}
    }
}

#[allow(non_snake_case)]
fn Color() -> View {
    view! { <Head><meta name="theme-color" content="#555555"/></Head> }
}

fn themes(body: &str) -> usize {
    body.matches("name=\"theme-color\"").count()
}

/// Both elements of a layout are sent, over those of `web_app`.
#[tokio::test]
async fn two_elements_of_the_app_win_over_web_app() {
    let temp = icons("pair-wins");
    let app = App::new()
        .layout(pair_layout)
        .route("/", |_| page())
        .public_dir(temp.join("public"))
        .web_app(web_app().theme_color_dark("#10141c"));
    let body = html(app).await;
    let pair = theme("#111111", LIGHT) + &theme("#222222", DARK);
    assert!(body.contains(&pair), "{body}");
    assert_eq!(themes(&body), 2, "{body}");
}

/// The order of the sources: the root layout, the inner layout, the page. A
/// `Head` of a component is a source too.
#[tokio::test]
async fn theme_colors_follow_the_order_of_the_layouts() {
    async fn own() -> View {
        view! {
            <Head><meta name="theme-color" content="#666666"/></Head>
            <h1>"Own"</h1>
        }
    }
    async fn component() -> View {
        view! { <h1>"Component"</h1> {Color()} }
    }
    let temp = icons("nested-themes");
    let app = || {
        App::new()
            .page("/inner", |_| page(), &[pair_layout, inner_layout])
            .page("/own", |_| own(), &[pair_layout, inner_layout])
            .page("/component", |_| component(), &[pair_layout, inner_layout])
            .public_dir(temp.join("public"))
    };
    let body = send(app(), "/inner", &[]).await.body;
    let pair = theme("#333333", LIGHT) + &theme("#444444", DARK);
    assert!(body.contains(&pair), "{body}");
    assert_eq!(themes(&body), 2, "{body}");
    for (path, color) in [("/own", "#666666"), ("/component", "#555555")] {
        let body = send(app(), path, &[]).await.body;
        let element = format!("<meta name=\"theme-color\" content=\"{color}\">");
        assert!(body.contains(&element), "{path}: {body}");
        assert_eq!(themes(&body), 1, "{path}: {body}");
    }
}
