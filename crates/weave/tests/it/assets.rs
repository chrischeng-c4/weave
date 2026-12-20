//! `asset`: the files of `public/` named by a hash of their content (ADR 0022).

use std::fs::{self, File};
use std::process::Command;
use std::time::SystemTime;

use axum::body::Body;
use axum::http::{HeaderMap, Method, Request, StatusCode};
use http_body_util::BodyExt;
use sha2::{Digest as _, Sha256};
use tower::ServiceExt;
use weave::{
    App, Head, HeadProps, PageRequest, PageResult, StaticSite, Suspense, SuspenseProps, View,
    asset, el, island, view,
};

use super::static_export::{Temp, files};

const IMMUTABLE: &str = "public, max-age=31536000, immutable";
const CSS: &str = "body { color: rgb(1, 2, 3); margin: 0; padding: 0; }\n";

fn hash(content: &str) -> String {
    Sha256::digest(content.as_bytes())[..8]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// A `public` folder with the usual files.
fn folder(name: &str) -> Temp {
    let temp = Temp::new(&format!("assets-{name}"));
    temp.write("public/style.css", CSS);
    temp.write("public/css/site.min.css", "a{}");
    temp.write("public/README", "readme");
    temp.write("public/a b.css", "b{}");
    temp.write("public/圖 檔.css", "c{}");
    temp.write("public/icons.svg", "<svg/>");
    temp.write("public/dir/inside.txt", "inside");
    temp.write("public/.hidden", "secret");
    temp
}

fn app(temp: &Temp) -> App {
    App::new()
        .public_dir(temp.join("public"))
        .package_dir(temp.join("no-pkg"))
}

/// A page whose body is the URL that `request.asset` gives for the query `p`.
async fn url_page(request: PageRequest) -> View {
    let url = request.asset(request.query("p").unwrap_or_default());
    view! { <p id="url">{url}</p> }
}

fn encode(text: &str) -> String {
    text.bytes()
        .map(|byte| {
            if byte.is_ascii_alphanumeric() || b"-_.~/".contains(&byte) {
                char::from(byte).to_string()
            } else {
                format!("%{byte:02X}")
            }
        })
        .collect()
}

struct Answer {
    status: StatusCode,
    headers: HeaderMap,
    body: Vec<u8>,
}

impl Answer {
    fn header(&self, name: &str) -> &str {
        self.headers
            .get(name)
            .map_or("", |value| value.to_str().expect("text"))
    }

    fn text(&self) -> String {
        String::from_utf8(self.body.clone()).expect("UTF-8")
    }
}

async fn send(app: App, method: Method, path: &str, headers: &[(&str, &str)]) -> Answer {
    let mut request = Request::builder().method(method).uri(path);
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let response = app
        .into_router()
        .oneshot(request.body(Body::empty()).expect("a request"))
        .await
        .expect("the router does not fail");
    let status = response.status();
    let headers = response.headers().clone();
    let body = response.into_body().collect().await.expect("the body");
    Answer {
        status,
        headers,
        body: body.to_bytes().to_vec(),
    }
}

async fn get(app: App, path: &str) -> Answer {
    send(app, Method::GET, path, &[]).await
}

/// What `request.asset(path)` gives in a page of `app`.
async fn url_of(app: App, path: &str) -> String {
    let answer = get(app.route("/u", url_page), &format!("/u?p={}", encode(path))).await;
    let body = answer.text();
    let start = body.find("<p id=\"url\">").expect("the URL") + "<p id=\"url\">".len();
    let end = body[start..].find("</p>").expect("the end");
    body[start..start + end]
        .replace("&lt;", "<")
        .replace("&amp;", "&")
}

/// The values of `attribute` in `html`.
fn values(html: &str, attribute: &str) -> Vec<String> {
    html.split(&format!("{attribute}=\""))
        .skip(1)
        .map(|rest| rest[..rest.find('"').expect("a quote")].to_owned())
        .collect()
}

#[tokio::test]
async fn the_name_has_the_hash_of_the_content() {
    let temp = folder("names");
    let cases = [
        ("/style.css", format!("/style.{}.css", hash(CSS))),
        (
            "/css/site.min.css",
            format!("/css/site.min.{}.css", hash("a{}")),
        ),
        ("/README", format!("/README.{}", hash("readme"))),
        ("/a b.css", format!("/a b.{}.css", hash("b{}"))),
        ("/a%20b.css", format!("/a%20b.{}.css", hash("b{}"))),
        ("/圖 檔.css", format!("/圖 檔.{}.css", hash("c{}"))),
        (
            "/icons.svg#menu",
            format!("/icons.{}.svg#menu", hash("<svg/>")),
        ),
        ("/style.css?v=1", format!("/style.{}.css?v=1", hash(CSS))),
        ("/style.css?a#b", format!("/style.{}.css?a#b", hash(CSS))),
    ];
    for (path, expected) in cases {
        assert_eq!(url_of(app(&temp), path).await, expected, "{path}");
    }
}

#[tokio::test]
async fn what_is_not_a_public_file_stays_as_it_is() {
    let temp = folder("unchanged");
    temp.write("outside.txt", "outside");
    for path in [
        "https://example.com/style.css",
        "//host/style.css",
        "style.css",
        "./style.css",
        "#top",
        "?tab=1",
        "",
        "/",
        "/missing.css",
        "/.hidden",
        "/../outside.txt",
        "/%2E%2E/outside.txt",
        "/dir",
        "/dir/",
        "/style.css/",
    ] {
        assert_eq!(url_of(app(&temp), path).await, path, "{path}");
    }
}

#[tokio::test]
async fn a_hashed_name_is_served_as_immutable() {
    let temp = folder("served");
    for path in [
        "/style.css",
        "/css/site.min.css",
        "/README",
        "/a b.css",
        "/圖 檔.css",
        "/icons.svg",
    ] {
        let url = url_of(app(&temp), path).await;
        let answer = get(app(&temp), &encode(&url)).await;
        let plain = get(app(&temp), &encode(path)).await;
        assert_ne!(url, path);
        assert_eq!(answer.status, StatusCode::OK, "{url}");
        assert_eq!(answer.body, plain.body, "{url}");
        assert_eq!(answer.header("cache-control"), IMMUTABLE, "{url}");
        assert_eq!(
            answer.header("content-type"),
            plain.header("content-type"),
            "{url}"
        );
        assert!(answer.header("etag").starts_with("W/\""), "{url}");
        assert_eq!(plain.header("cache-control"), "", "{path}");
    }
}

#[tokio::test]
async fn a_plain_name_is_served_as_before() {
    let temp = folder("plain");
    let answer = get(app(&temp), "/style.css").await;
    let metadata = fs::metadata(temp.join("public/style.css")).expect("the file");
    let since = metadata
        .modified()
        .expect("a time")
        .duration_since(SystemTime::UNIX_EPOCH)
        .expect("after the epoch");
    assert_eq!(
        answer.header("etag"),
        format!("W/\"{:x}-{:x}\"", metadata.len(), since.as_nanos())
    );
    assert_eq!(answer.header("cache-control"), "");
}

#[tokio::test]
async fn a_real_file_with_a_hashed_name_wins() {
    let temp = folder("real");
    let name = "x.0123456789abcdef.css";
    temp.write("public/x.css", "x{}");
    temp.write(&format!("public/{name}"), "real{}");
    let answer = get(app(&temp), &format!("/{name}")).await;
    assert_eq!(answer.text(), "real{}");
    assert_eq!(answer.header("cache-control"), "");
    // Its own hashed name has the hash of its own content.
    let url = url_of(app(&temp), &format!("/{name}")).await;
    assert_eq!(url, format!("/x.0123456789abcdef.{}.css", hash("real{}")));
    let answer = get(app(&temp), &url).await;
    assert_eq!(answer.text(), "real{}");
    assert_eq!(answer.header("cache-control"), IMMUTABLE);
}

#[tokio::test]
async fn a_name_that_is_not_hashed_is_not_found() {
    let temp = folder("not-found");
    let good = hash(CSS);
    for path in [
        format!("/style.{}.css", good.to_uppercase()),
        format!("/style.{}.css", &good[1..]),
        format!("/style.{good}0.css"),
        "/style.0123456789abcdeg.css".to_owned(),
        format!("/missing.{good}.css"),
        format!("/.hidden.{good}"),
        format!("/.{good}"),
        format!("/dir/.{good}.txt"),
        format!("/%2E%2E/outside.{good}.txt"),
        format!("/dir.{good}"),
    ] {
        temp.write("outside.txt", "outside");
        let answer = get(app(&temp), &path).await;
        assert_eq!(answer.status, StatusCode::NOT_FOUND, "{path}");
        assert_eq!(answer.header("cache-control"), "", "{path}");
    }
}

#[tokio::test]
async fn another_hash_gets_the_present_file_without_cache() {
    let temp = folder("stale");
    let answer = get(app(&temp), "/style.0123456789abcdef.css").await;
    assert_eq!(answer.status, StatusCode::OK);
    assert_eq!(answer.text(), CSS);
    assert_eq!(answer.header("cache-control"), "no-cache");
    assert_eq!(answer.header("content-type"), "text/css; charset=utf-8");
}

/// Writes `content` and keeps the modification time.
fn rewrite(temp: &Temp, path: &str, content: &str) {
    let path = temp.join(path);
    let time = fs::metadata(&path)
        .expect("the file")
        .modified()
        .expect("a time");
    fs::write(&path, content).expect("the file");
    File::options()
        .write(true)
        .open(&path)
        .expect("the file")
        .set_modified(time)
        .expect("the time");
}

#[tokio::test]
async fn a_changed_file_is_not_immutable_under_the_old_name() {
    let temp = folder("changed");
    let router = app(&temp).route("/u", url_page).into_router();
    let call = |path: String, tag: Option<String>| {
        let router = router.clone();
        async move {
            let mut request = Request::builder().uri(path);
            if let Some(tag) = tag {
                request = request.header("if-none-match", tag);
            }
            let response = router
                .oneshot(request.body(Body::empty()).expect("a request"))
                .await
                .expect("a response");
            let status = response.status();
            let headers = response.headers().clone();
            let body = response.into_body().collect().await.expect("the body");
            Answer {
                status,
                headers,
                body: body.to_bytes().to_vec(),
            }
        }
    };
    let old = format!("/style.{}.css", hash(CSS));
    let first = call(old.clone(), None).await;
    assert_eq!(first.header("cache-control"), IMMUTABLE);
    let tag = first.header("etag").to_owned();
    assert!(
        call("/u?p=/style.css".into(), None)
            .await
            .text()
            .contains(&old)
    );

    // Another content of another size.
    let longer = format!("{CSS}p{{}}\n");
    temp.write("public/style.css", &longer);
    let answer = call(old.clone(), Some(tag.clone())).await;
    assert_eq!(answer.status, StatusCode::OK);
    assert_eq!(answer.text(), longer);
    assert_eq!(answer.header("cache-control"), "no-cache");
    let page = call("/u?p=/style.css".into(), None).await.text();
    assert!(
        page.contains(&format!("/style.{}.css", hash(&longer))),
        "{page}"
    );

    // The same size and the same modification time.
    let same = longer.replace("margin", "border");
    assert_eq!(same.len(), longer.len());
    let current = format!("/style.{}.css", hash(&longer));
    let tag = call(current.clone(), None).await.header("etag").to_owned();
    rewrite(&temp, "public/style.css", &same);
    let answer = call(current.clone(), Some(tag)).await;
    assert_eq!(answer.status, StatusCode::OK);
    assert_eq!(answer.text(), same);
    assert_eq!(answer.header("cache-control"), "no-cache");
}

/// Unix gives a changed or a replaced file another change time or inode.
#[cfg(unix)]
#[tokio::test]
async fn a_page_gets_the_new_hash_when_size_and_time_stay() {
    let temp = folder("same-key");
    let router = app(&temp).route("/u", url_page).into_router();
    let page = || {
        let router = router.clone();
        async move {
            let request = Request::get("/u?p=/style.css").body(Body::empty());
            let response = router.oneshot(request.expect("a request")).await;
            let body = response.expect("a response").into_body().collect().await;
            String::from_utf8(body.expect("the body").to_bytes().to_vec()).expect("UTF-8")
        }
    };
    assert!(page().await.contains(&hash(CSS)));
    // The clock of the change time of some kernels moves in steps.
    let step = || std::thread::sleep(std::time::Duration::from_millis(50));

    // Written in place.
    let written = CSS.replace("margin", "border");
    step();
    rewrite(&temp, "public/style.css", &written);
    let body = page().await;
    assert!(body.contains(&hash(&written)), "{body}");

    // Replaced by another file, as a deployment does it.
    let replaced = CSS.replace("margin", "insets");
    let path = temp.join("public/style.css");
    let time = fs::metadata(&path)
        .and_then(|metadata| metadata.modified())
        .expect("a time");
    temp.write("new.css", &replaced);
    File::options()
        .write(true)
        .open(temp.join("new.css"))
        .and_then(|file| file.set_modified(time))
        .expect("the time");
    step();
    fs::rename(temp.join("new.css"), &path).expect("the new file");
    let body = page().await;
    assert!(body.contains(&hash(&replaced)), "{body}");
}

#[tokio::test]
async fn a_conditional_request_and_head_follow_the_same_rule() {
    let temp = folder("conditional");
    let good = format!("/style.{}.css", hash(CSS));
    let stale = "/style.0123456789abcdef.css";
    for (path, cache) in [(good.as_str(), IMMUTABLE), (stale, "no-cache")] {
        let tag = get(app(&temp), path).await.header("etag").to_owned();
        let answer = send(app(&temp), Method::GET, path, &[("if-none-match", &tag)]).await;
        assert_eq!(answer.status, StatusCode::NOT_MODIFIED, "{path}");
        assert!(answer.body.is_empty());
        assert_eq!(answer.header("cache-control"), cache, "{path}");
        assert_eq!(answer.header("etag"), tag);

        let answer = send(app(&temp), Method::HEAD, path, &[]).await;
        assert_eq!(answer.status, StatusCode::OK, "{path}");
        assert!(answer.body.is_empty());
        assert_eq!(answer.header("cache-control"), cache, "{path}");
        assert_eq!(answer.header("etag"), tag);
    }
    // `*` does not say which content the client has.
    let answer = send(app(&temp), Method::GET, &good, &[("if-none-match", "*")]).await;
    assert_eq!(answer.status, StatusCode::NOT_MODIFIED);
    assert_eq!(answer.header("cache-control"), "no-cache");
}

#[tokio::test]
async fn a_hashed_name_is_compressed() {
    let temp = folder("compressed");
    temp.write("public/style.css", &CSS.repeat(20));
    let url = format!("/style.{}.css", hash(&CSS.repeat(20)));
    for encoding in ["gzip", "br"] {
        let answer = send(
            app(&temp),
            Method::GET,
            &url,
            &[("accept-encoding", encoding)],
        )
        .await;
        assert_eq!(answer.header("content-encoding"), encoding);
        assert_eq!(answer.header("cache-control"), IMMUTABLE);
        assert!(answer.header("vary").contains("accept-encoding"));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_hash_is_made_on_the_multi_thread_runtime() {
    let temp = folder("multi");
    let url = url_of(app(&temp), "/style.css").await;
    assert_eq!(url, format!("/style.{}.css", hash(CSS)));
    let router = app(&temp).route("/u", url_page).into_router();
    let requests = (0..16).map(|_| {
        let router = router.clone();
        tokio::spawn(async move {
            let request = Request::get("/u?p=/style.css").body(Body::empty());
            let response = router.oneshot(request.expect("a request")).await;
            let body = response.expect("a response").into_body().collect().await;
            String::from_utf8(body.expect("the body").to_bytes().to_vec()).expect("UTF-8")
        })
    });
    for request in requests.collect::<Vec<_>>() {
        assert!(request.await.expect("no panic").contains(&url));
    }
}

#[test]
fn outside_a_server_render_the_path_does_not_change() {
    let html = weave::render(el("a").attr("href", asset("/style.css")).into()).html;
    assert_eq!(html, "<a href=\"/style.css\"></a>");
}

fn layout(page: View) -> View {
    view! {
        <html lang="en">
            <head>
                <meta charset="utf-8"/>
                <link rel="stylesheet" href=asset("/style.css")/>
            </head>
            <body>{page}</body>
        </html>
    }
}

fn pictures() -> View {
    view! { <img src=asset("/icons.svg") data-shown=asset("/README")/> }
}

#[island]
fn LinkIsland(prop: String) -> View {
    view! { <a href=asset("/style.css") data-prop=prop>"sheet"</a> }
}

async fn parts_page(request: PageRequest) -> View {
    let prop = request.asset("/style.css");
    view! {
        <Head><link rel="icon" href=asset("/icons.svg")/></Head>
        {pictures()}
        <LinkIsland prop=prop/>
        <b data-after=asset("/README")></b>
        <Suspense fallback="wait" content={late()}/>
    }
}

async fn late() -> View {
    tokio::task::yield_now().await;
    view! { <i data-late=asset("/a b.css")></i> }
}

async fn not_found_page(request: PageRequest) -> View {
    let url = request.asset("/README");
    view! { <p data-string=url data-value=asset("/README")></p> }
}

async fn error_page(request: PageRequest) -> View {
    not_found_page(request).await
}

async fn failing(_request: PageRequest) -> PageResult {
    PageResult::Error("on purpose".to_owned())
}

async fn form_page(_request: PageRequest) -> View {
    view! { <form method="post"><button>"Send"</button></form> }
}

fn whole_app(temp: &Temp) -> App {
    app(temp)
        .layout(layout)
        .route("/parts", parts_page)
        .route("/fail", failing)
        .route("/form", form_page)
        .action("/form", form_page)
        .route("/answer", form_page)
        .action("/answer", |_| async { pictures() })
        .not_found(not_found_page)
        .error(error_page)
}

#[tokio::test]
async fn every_part_of_a_page_gets_the_hashed_names() {
    let temp = folder("pages");
    let style = format!("/style.{}.css", hash(CSS));
    let icons = format!("/icons.{}.svg", hash("<svg/>"));
    let readme = format!("/README.{}", hash("readme"));
    let spaced = format!("/a b.{}.css", hash("b{}"));

    for base in ["", "/app"] {
        let make = || match base {
            "" => whole_app(&temp),
            base => whole_app(&temp).base_path(base),
        };
        let body = get(make(), "/parts").await.text();
        assert!(
            body.contains(&format!("<link rel=\"stylesheet\" href=\"{base}{style}\">")),
            "layout: {body}"
        );
        assert!(
            body.contains(&format!("<link rel=\"icon\" href=\"{base}{icons}\">")),
            "Head: {body}"
        );
        assert!(
            body.contains(&format!(
                "<img src=\"{base}{icons}\" data-shown=\"{base}{readme}\">"
            )),
            "page: {body}"
        );
        // In the island: the plain name. Its prop: the hashed one.
        assert!(
            body.contains(&format!(
                "<a href=\"{base}/style.css\" data-prop=\"{base}{style}\">"
            )),
            "island: {body}"
        );
        assert!(
            body.contains(&format!("data-after=\"{base}{readme}\"")),
            "after the island: {body}"
        );
        assert!(
            body.contains(&format!("<i data-late=\"{base}{spaced}\">")),
            "late part: {body}"
        );

        for (path, status) in [("/nope", 404), ("/fail", 500)] {
            let answer = get(make(), path).await;
            assert_eq!(answer.status.as_u16(), status, "{path}");
            let body = answer.text();
            assert!(
                body.contains(&format!(
                    "data-string=\"{base}{readme}\" data-value=\"{base}{readme}\""
                )),
                "{path}: {body}"
            );
            assert!(body.contains(&format!("href=\"{base}{style}\"")), "{body}");
        }

        let answer = send(
            make(),
            Method::POST,
            "/answer",
            &[
                ("content-type", "application/x-www-form-urlencoded"),
                ("sec-fetch-site", "same-origin"),
            ],
        )
        .await;
        assert_eq!(answer.status, StatusCode::OK, "{}", answer.text());
        assert!(
            answer.text().contains(&format!("src=\"{base}{icons}\"")),
            "{}",
            answer.text()
        );
    }

    // A nested app: the URL of the page works.
    let nested = || whole_app(&temp).base_path_nested("/app");
    let body = get(nested(), "/app/parts").await.text();
    let url = values(&body, "href")
        .into_iter()
        .find(|url| url.ends_with(".css"))
        .expect("the style sheet");
    assert_eq!(url, format!("/app{style}"));
    assert_eq!(get(nested(), &url).await.header("cache-control"), IMMUTABLE);
}

#[tokio::test]
async fn the_development_mode_uses_the_plain_names() {
    let temp = folder("dev");
    let body = get(whole_app(&temp).dev("1").base_path("/app"), "/parts")
        .await
        .text();
    assert!(body.contains("href=\"/app/style.css\""), "{body}");
    assert!(body.contains("data-prop=\"/app/style.css\""), "{body}");
    assert!(body.contains("data-late=\"/app/a b.css\""), "{body}");
    assert!(!body.contains(&hash(CSS)), "{body}");
}

#[tokio::test]
async fn a_route_that_matches_a_hashed_name_and_finds_nothing_gives_the_file() {
    let temp = folder("route");
    let app = app(&temp).route("/{name}", |_| async { PageResult::NotFound });
    let answer = get(app, &format!("/style.{}.css", hash(CSS))).await;
    assert_eq!(answer.text(), CSS);
    assert_eq!(answer.header("cache-control"), IMMUTABLE);
}

/// Run by the next test in a process of its own, to read its standard error.
#[tokio::test]
async fn missing_files_for_the_log_test() {
    let Some(dir) = std::env::var_os("WEAVE_TEST_LOG_ASSETS") else {
        return;
    };
    let app = App::new()
        .public_dir(dir)
        .route("/m", |request: PageRequest| async move {
            let first = request.asset("/gone.css");
            view! { <p data-a=first data-b=asset("/gone.css") data-c=asset("/other.css") data-d=asset("//host.test/x.css") data-e=asset("https://host.test/y.css")></p> }
        });
    let router = app.into_router();
    for _ in 0..3 {
        let request = Request::get("/m").body(Body::empty()).expect("a request");
        router.clone().oneshot(request).await.expect("a response");
    }
}

#[test]
fn a_missing_file_is_logged_one_time_for_each_path() {
    let temp = folder("log");
    let output = Command::new(std::env::current_exe().expect("the test program"))
        .args([
            "assets::missing_files_for_the_log_test",
            "--exact",
            "--nocapture",
        ])
        .env("WEAVE_TEST_LOG_ASSETS", temp.join("public"))
        .output()
        .expect("the test runs");
    assert!(output.status.success());
    let log = String::from_utf8_lossy(&output.stderr);
    for path in ["/gone.css", "/other.css"] {
        assert_eq!(log.matches(path).count(), 1, "{log}");
    }
    // Another host is not a file of this app, so it is not a missing one.
    assert!(!log.contains("host.test"), "{log}");
}

fn export_layout(page: View) -> View {
    view! {
        <html lang="en">
            <head><link rel="stylesheet" href=asset("/style.css")/></head>
            <body>{page}</body>
        </html>
    }
}

async fn export_page(request: PageRequest) -> View {
    let url = request.asset("/css/site.min.css");
    view! { <p data-url=url>{pictures()}<LinkIsland prop="p".to_owned()/></p> }
}

fn export_app(temp: &Temp) -> App {
    app(temp)
        .layout(export_layout)
        .route("/", export_page)
        .route("/about", export_page)
        .not_found(|_| async {
            view! { <img src=asset("/a b.css")/> }
        })
        .static_site(StaticSite::new())
}

#[tokio::test]
async fn an_export_writes_the_hashed_files() {
    let temp = folder("export");
    export_app(&temp)
        .base_path("/base")
        .export(temp.join("out"))
        .await
        .expect("the export");
    let out = files(&temp.join("out"));
    let style = format!("style.{}.css", hash(CSS));
    let expected = [
        (style.clone(), CSS),
        (format!("css/site.min.{}.css", hash("a{}")), "a{}"),
        (format!("icons.{}.svg", hash("<svg/>")), "<svg/>"),
        (format!("README.{}", hash("readme")), "readme"),
        (format!("a b.{}.css", hash("b{}")), "b{}"),
        ("style.css".to_owned(), CSS),
        ("README".to_owned(), "readme"),
    ];
    for (name, content) in expected {
        assert_eq!(
            out.get(&name).map(Vec::as_slice),
            Some(content.as_bytes()),
            "{name} of {:?}",
            out.keys()
        );
    }
    let index = String::from_utf8(out["index.html"].clone()).expect("UTF-8");
    assert!(
        index.contains(&format!("href=\"/base/{style}\"")),
        "{index}"
    );
    assert!(index.contains("<a href=\"/base/style.css\""), "{index}");
    // A file that no page asks for has no hashed copy.
    assert_eq!(
        out.keys().filter(|name| name.starts_with("dir/")).count(),
        1,
        "{:?}",
        out.keys()
    );

    export_app(&temp)
        .base_path("/base")
        .export(temp.join("again"))
        .await
        .expect("the export");
    assert_eq!(files(&temp.join("again")), out);
}

async fn export_problems(app: App, temp: &Temp) -> Vec<String> {
    let out = temp.join("out");
    let error = app.export(&out).await.expect_err("the export must fail");
    assert!(!out.exists(), "nothing is written");
    error.problems().to_vec()
}

#[tokio::test]
async fn a_missing_file_stops_the_export_and_names_the_page() {
    let temp = folder("export-missing");
    let app = app(&temp)
        .route("/ok", export_page)
        .route("/bad", |_| async {
            view! { <img src=asset("/gone.png")/> }
        })
        .route("/text", |request: PageRequest| async move {
            let url = request.asset("/gone.txt");
            view! { <p>{url}</p> }
        });
    let problems = export_problems(app, &temp).await;
    assert!(
        problems
            .iter()
            .any(|line| line.starts_with("/bad:") && line.contains("/gone.png")),
        "{problems:#?}"
    );
    assert!(
        problems
            .iter()
            .any(|line| line.starts_with("/text:") && line.contains("/gone.txt")),
        "{problems:#?}"
    );
    assert_eq!(problems.len(), 2, "{problems:#?}");
}

#[tokio::test]
async fn a_file_that_changes_during_the_export_is_a_problem() {
    let temp = folder("export-change");
    let file = temp.join("public/style.css");
    let app = app(&temp).route("/", move |request: PageRequest| {
        let file = file.clone();
        async move {
            let url = request.asset("/style.css");
            fs::write(file, "changed{}").expect("the file");
            view! { <p>{url}</p> }
        }
    });
    let problems = export_problems(app, &temp).await;
    assert!(
        problems
            .iter()
            .any(|line| line.starts_with("/:") && line.contains("changed")),
        "{problems:#?}"
    );
}

#[tokio::test]
async fn a_real_file_with_the_hashed_name_is_a_problem_of_the_export() {
    let temp = folder("export-real");
    temp.write(&format!("public/style.{}.css", hash(CSS)), "other{}");
    let app = app(&temp).route("/", |_| async {
        view! { <link rel="stylesheet" href=asset("/style.css")/> }
    });
    let problems = export_problems(app, &temp).await;
    assert!(
        problems.iter().any(|line| line.contains("two sources")),
        "{problems:#?}"
    );
}

fn decode(url: &str) -> String {
    percent_encoding::percent_decode_str(url)
        .decode_utf8()
        .expect("UTF-8")
        .into_owned()
}

/// A static host looks for the name that the URL of the page decodes to.
#[tokio::test]
async fn an_export_writes_the_name_that_the_url_decodes_to() {
    let temp = folder("export-names");
    let cases = [
        ("/a%2Ecss", "a{}"),
        ("/a b.css", "b{}"),
        ("/a%20b.css", "b{}"),
        ("/圖 檔.css", "c{}"),
        ("/%E5%9C%96%20%E6%AA%94.css", "c{}"),
        ("/css%2Fsite.min.css", "a{}"),
        ("/css/site%2Emin.css", "a{}"),
        ("/css//site.min.css", "a{}"),
    ];
    temp.write("public/a.css", "a{}");
    let app = app(&temp).route("/", move |request: PageRequest| async move {
        let urls: Vec<String> = cases.iter().map(|(path, _)| request.asset(path)).collect();
        view! { <p data-urls=urls.join("|")></p> }
    });
    app.export(temp.join("out")).await.expect("the export");
    let out = files(&temp.join("out"));
    let index = String::from_utf8(out["index.html"].clone()).expect("UTF-8");
    let urls = values(&index, "data-urls").remove(0);
    for (url, (path, content)) in urls.split('|').zip(cases) {
        assert!(url.contains(&hash(content)), "{path}: {url}");
        // A file system has one `/` where the URL has two.
        let name = decode(url.trim_start_matches('/')).replace("//", "/");
        assert_eq!(
            out.get(&name).map(Vec::as_slice),
            Some(content.as_bytes()),
            "{path}: {name} of {:?}",
            out.keys()
        );
    }
}
