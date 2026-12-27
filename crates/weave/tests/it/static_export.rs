//! `App::export`: the pages of an app as files (ADR 0021).

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use hello::islands::swap::{SwapProbe, SwapProbeProps};
use sha2::{Digest as _, Sha256};
use weave::{
    App, Cookie, Csp, Head, HeadProps, Metadata, PageRequest, PageResult, Robots, Security, Site,
    Sitemap, StaticSite, Suspense, SuspenseProps, View, view,
};

/// The number of the next folder of this process. Two tests may give one label.
static NEXT: AtomicUsize = AtomicUsize::new(0);

/// A folder of one test. It is removed at the end.
pub(super) struct Temp(PathBuf);

impl Temp {
    pub(super) fn new(name: &str) -> Self {
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "weave-export-{}-{number}-{name}",
            std::process::id()
        ));
        fs::create_dir(&dir).expect("a new folder");
        Self(dir)
    }

    pub(super) fn join(&self, path: &str) -> PathBuf {
        self.0.join(path)
    }

    pub(super) fn write(&self, path: &str, content: &str) {
        let path = self.join(path);
        fs::create_dir_all(path.parent().expect("a parent")).expect("the folder");
        fs::write(path, content).expect("the file");
    }

    pub(super) fn read(&self, path: &str) -> String {
        fs::read_to_string(self.join(path)).unwrap_or_else(|error| panic!("{path}: {error}"))
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

// Two folders with one label in one process: they must be different, and
// removing one must leave the other. The tests of `web_app` use this too.
#[test]
fn two_folders_with_one_label_are_different_and_removing_one_keeps_the_other() {
    let first = Temp::new("same-label");
    let second = Temp::new("same-label");
    assert_ne!(first.join("a.txt"), second.join("a.txt"));
    first.write("a.txt", "first");
    second.write("a.txt", "second");
    drop(first);
    assert_eq!(second.read("a.txt"), "second");
}

/// Every file below `dir`, with its bytes.
pub(super) fn files(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(root: &Path, dir: &Path, found: &mut BTreeMap<String, Vec<u8>>) {
        for entry in fs::read_dir(dir).expect("a folder") {
            let path = entry.expect("an entry").path();
            if path.is_dir() {
                walk(root, &path, found);
            } else {
                let name = path.strip_prefix(root).expect("below the root");
                let name = name.to_str().expect("UTF-8").replace('\\', "/");
                found.insert(name, fs::read(&path).expect("a file"));
            }
        }
    }
    let mut found = BTreeMap::new();
    walk(dir, dir, &mut found);
    found
}

pub(super) fn names(dir: &Path) -> Vec<String> {
    files(dir).into_keys().collect()
}

fn layout(page: View) -> View {
    view! {
        <html lang="en">
            <head><meta charset="utf-8"/><title>"Site"</title></head>
            <body>{page}</body>
        </html>
    }
}

async fn text(request: PageRequest) -> View {
    let path = request.path().to_owned();
    let param = ["slug", "rest", "name"]
        .iter()
        .find_map(|name| request.param(name))
        .unwrap_or_default()
        .to_owned();
    view! { <p>"path="{path}" param="{param}</p> }
}

/// An app with the layout and without public files or a package.
fn base(temp: &Temp) -> App {
    App::new()
        .layout(layout)
        .public_dir(temp.join("no-public"))
        .package_dir(temp.join("no-pkg"))
}

fn entries(list: &[&str]) -> StaticSite {
    let list: Vec<String> = list.iter().map(|path| (*path).to_owned()).collect();
    StaticSite::new().entries(move || {
        let list = list.clone();
        async move { Ok::<_, String>(list) }
    })
}

/// The problems of an export that must fail and write nothing.
async fn problems(app: App, temp: &Temp) -> Vec<String> {
    let out = temp.join("out");
    let error = app.export(&out).await.expect_err("the export must fail");
    assert!(!out.exists(), "nothing is written: {:?}", names(&out));
    error.problems().to_vec()
}

#[track_caller]
fn has(problems: &[String], start: &str, part: &str) {
    assert!(
        problems
            .iter()
            .any(|line| line.starts_with(start) && line.contains(part)),
        "no problem {start} … {part} in {problems:#?}"
    );
}

#[tokio::test]
async fn the_pages_and_the_files_are_written() {
    let temp = Temp::new("files");
    temp.write("public/style.css", "body{}");
    temp.write("public/img/a b.svg", "<svg/>");
    temp.write("public/.env", "secret");
    temp.write("public/.git/config", "secret");
    temp.write("public/a\\b.txt", "backslash");
    let site = Site::new("https://example.com")
        .expect("an origin")
        .sitemap(Sitemap::new().static_pages())
        .robots(Robots::new().disallow("/private"));
    let app = base(&temp)
        .public_dir(temp.join("public"))
        .site(site)
        .not_found(|_: PageRequest| async {
            view! { <h1>"Nothing here"</h1> }
        })
        .route("/", |_: PageRequest| async {
            PageResult::from(view! { <h1>"Home"</h1> }).meta(Metadata::new("Home").canonical("/"))
        })
        .page("/about", text, &[layout])
        .route("/blog/{slug}", text)
        .route("/docs/{*rest}", text)
        .static_site(entries(&["/blog/first", "/docs/a/b"]));
    let out = temp.join("out");
    app.export(&out).await.expect("the export");

    assert_eq!(
        names(&out),
        [
            ".nojekyll",
            "404.html",
            "about/index.html",
            "blog/first/index.html",
            "docs/a/b/index.html",
            "img/a b.svg",
            "index.html",
            "robots.txt",
            "sitemap.xml",
            "style.css",
        ]
    );
    let read = |path: &str| temp.read(&format!("out/{path}"));
    let home = read("index.html");
    assert!(home.starts_with("<!DOCTYPE html>"), "{home}");
    assert!(home.contains("<h1>Home</h1>"), "{home}");
    assert!(home.contains("href=\"https://example.com/\""), "{home}");
    assert!(read("blog/first/index.html").contains("path=/blog/first param=first"));
    assert!(read("docs/a/b/index.html").contains("param=a/b"));
    let missing = read("404.html");
    assert!(missing.contains("<h1>Nothing here</h1>"), "{missing}");
    assert!(missing.contains("<html lang=\"en\">"), "{missing}");
    assert!(read("sitemap.xml").contains("<loc>https://example.com/about</loc>"));
    assert!(read("robots.txt").contains("Disallow: /private"));
    assert_eq!(read("style.css"), "body{}");
    assert_eq!(read(".nojekyll"), "");
}

#[tokio::test]
async fn html_files_lets_a_page_and_a_page_below_it_exist() {
    let temp = Temp::new("html");
    let app = base(&temp)
        .route("/", text)
        .route("/a", text)
        .route("/a/b", text)
        .static_site(StaticSite::new().html_files());
    app.export(temp.join("out")).await.expect("the export");
    assert_eq!(
        names(&temp.join("out")),
        [".nojekyll", "404.html", "a.html", "a/b.html", "index.html"]
    );
}

#[tokio::test]
async fn exclude_takes_a_pattern_or_a_path() {
    let temp = Temp::new("exclude");
    let app = base(&temp)
        .route("/", text)
        .route("/search", text)
        .route("/admin/{id}", text)
        .route("/blog/{slug}", text)
        .static_site(entries(&["/blog/a", "/blog/b"]).exclude(&[
            "/search",
            "/admin/{id}",
            "/blog/b",
        ]));
    app.export(temp.join("out")).await.expect("the export");
    assert_eq!(
        names(&temp.join("out")),
        [".nojekyll", "404.html", "blog/a/index.html", "index.html"]
    );
}

#[tokio::test]
async fn an_exclude_or_an_entry_that_matches_nothing_is_an_error() {
    let temp = Temp::new("typo");
    let app = base(&temp)
        .route("/", text)
        .route("/about", text)
        .route("/blog/{slug}", text)
        .static_site(entries(&["/nowhere", "/about"]).exclude(&["/serach", "/blog/{id}"]));
    let found = problems(app, &temp).await;
    has(&found, "/serach", "matches no page");
    has(&found, "/blog/{id}", "matches no page");
    has(&found, "/blog/{slug}", "no entry");
    has(&found, "/nowhere", "no page route with a parameter");
    has(&found, "/about", "no page route with a parameter");
}

#[tokio::test]
async fn a_function_for_the_entries_that_fails_is_a_problem() {
    async fn fails() -> Result<Vec<String>, String> {
        Err("the store is down".to_owned())
    }
    async fn panics() -> Result<Vec<String>, String> {
        panic!("boom")
    }
    async fn slow() -> Result<Vec<String>, String> {
        std::future::pending().await
    }
    for (name, site, part) in [
        (
            "fails",
            StaticSite::new().entries(fails),
            "the store is down",
        ),
        ("panics", StaticSite::new().entries(panics), "panicked"),
        (
            "slow",
            StaticSite::new().entries(slow),
            "did not finish in time",
        ),
    ] {
        let temp = Temp::new(name);
        let app = base(&temp)
            .timeout(Duration::from_millis(100))
            .route("/", text)
            .route("/blog/{slug}", text)
            .static_site(site);
        has(&problems(app, &temp).await, "entries", part);
    }
}

#[tokio::test]
async fn the_problems_of_all_pages_are_reported_together() {
    let temp = Temp::new("problems");
    let app = base(&temp)
        .route("/z-action", text)
        .action("/z-action", |_: PageRequest| async { PageResult::NotFound })
        .route("/redirect", |_: PageRequest| async {
            PageResult::Redirect("/".to_owned())
        })
        .route("/external", |_: PageRequest| async {
            PageResult::ExternalRedirect("https://example.com".to_owned()).permanent()
        })
        .route("/missing", |_: PageRequest| async { PageResult::NotFound })
        .route("/error", |_: PageRequest| async {
            PageResult::Error("broken".to_owned())
        })
        .route("/panic", |_: PageRequest| async {
            if true {
                panic!("boom");
            }
            PageResult::NotFound
        })
        .route("/slow", |_: PageRequest| async {
            std::future::pending::<PageResult>().await
        })
        .route("/status", |_: PageRequest| async {
            PageResult::from(view! { <p>"made"</p> }).status(201)
        })
        .route("/cookie", |_: PageRequest| async {
            PageResult::from(view! { <p>"hi"</p> }).cookie(Cookie::new("seen", "1"))
        })
        .route("/", text)
        .timeout(Duration::from_millis(200));
    let found = problems(app, &temp).await;
    assert_eq!(found.len(), 9, "{found:#?}");
    has(&found, "/z-action", "action");
    has(&found, "/redirect", "303");
    has(&found, "/external", "308");
    has(&found, "/missing", "404");
    has(&found, "/error", "500");
    has(&found, "/panic", "panicked");
    has(&found, "/slow", "did not finish in time");
    has(&found, "/status", "201");
    has(&found, "/cookie", "set-cookie");
    let mut sorted = found.clone();
    sorted.sort();
    assert_eq!(found, sorted, "sorted by path");
}

#[tokio::test]
async fn a_failed_404_page_is_a_problem() {
    let temp = Temp::new("bad-404");
    let app = base(&temp)
        .route("/", text)
        .not_found(|_: PageRequest| async { PageResult::Error("broken".to_owned()) });
    has(&problems(app, &temp).await, "/404.html", "404 page");
}

#[tokio::test]
async fn a_path_that_is_not_safe_as_a_file_name_is_refused() {
    let temp = Temp::new("unsafe");
    let long = format!("/p/{}", "a".repeat(256));
    let bad = [
        "p/x",
        "/p/..",
        "/p/.",
        "/p/../../x",
        "/p/%2e%2e",
        "/p/%2E%2e/x",
        "/p/a%2Fb",
        "/p/a%2f..%2fb",
        "/p/a%5Cb",
        "/p/a\\b",
        "/p//x",
        "/p/x/",
        "/p/.hidden",
        "/p/%2Ehidden",
        "/p/a\u{1}b",
        "/p/a\nb",
        "/p/a%00",
        "/p/a%7F",
        "/p/a?b",
        "/p/a#b",
        "/p/a%3Fb",
        "/p/a%23b",
        "/p/100%",
        "/p/%zz",
        "/p/%ff",
        long.as_str(),
    ];
    let app = base(&temp)
        .route("/p/{*rest}", text)
        .static_site(entries(&bad));
    let found = problems(app, &temp).await;
    for path in bad {
        assert!(
            found.iter().any(
                |line| line.starts_with(&format!("{}: ", path.escape_debug()))
                    && line.contains("cannot be a file")
            ),
            "{path:?} is not refused: {found:#?}"
        );
    }
    // The route has an entry, so this is not reported on top.
    assert_eq!(found.len(), bad.len(), "{found:#?}");
    assert!(!temp.join("x").exists());
}

#[tokio::test]
async fn a_name_outside_ascii_is_the_decoded_text() {
    let temp = Temp::new("unicode");
    let long = "b".repeat(255);
    let paths = [
        "/p/台北".to_owned(),
        "/p/%E9%AB%98%E9%9B%84".to_owned(),
        "/p/a b".to_owned(),
        "/p/50%25".to_owned(),
        format!("/p/{long}"),
    ];
    let list: Vec<&str> = paths.iter().map(String::as_str).collect();
    let app = base(&temp)
        .route("/p/{name}", text)
        .static_site(entries(&list));
    app.export(temp.join("out")).await.expect("the export");
    let read = |name: &str| temp.read(&format!("out/p/{name}/index.html"));
    assert!(read("台北").contains("param=台北"));
    assert!(read("高雄").contains("param=高雄"));
    assert!(read("a b").contains("param=a b"));
    assert!(read("50%").contains("param=50%"));
    assert!(read(&long).contains("param=b"));
}

#[tokio::test]
async fn two_sources_for_one_file_are_an_error() {
    let temp = Temp::new("two");
    temp.write("public/about", "a file");
    temp.write("public/p/b/index.html", "a file");
    temp.write("public/Up/x.txt", "a file");
    temp.write("public/sitemap.xml", "a file");
    let site = Site::new("https://example.com")
        .expect("an origin")
        .sitemap(Sitemap::new());
    let app = base(&temp)
        .public_dir(temp.join("public"))
        .site(site)
        .route("/about", text)
        .route("/up/{name}", text)
        .route("/p/{name}", text)
        .static_site(entries(&[
            "/p/a", "/p/A", "/p/b", "/up/y", "/p/c", "/p/%63",
        ]));
    let found = problems(app, &temp).await;
    has(&found, "/p/a", "two sources");
    has(&found, "/p/b", "two sources");
    has(&found, "/about", "two sources");
    has(&found, "/up/y", "two sources");
    has(&found, "/sitemap.xml", "two sources");
    has(&found, "/p/c", "two sources");
}

#[tokio::test]
async fn the_page_404_and_the_404_page_are_two_sources_with_html_files() {
    let temp = Temp::new("two-404");
    let app = base(&temp)
        .route("/404", text)
        .route("/index", text)
        .route("/", text)
        .static_site(StaticSite::new().html_files());
    let found = problems(app, &temp).await;
    has(&found, "/404", "two sources");
    has(&found, "/index", "two sources");
}

#[tokio::test]
async fn a_sitemap_of_more_than_one_file_is_an_error() {
    let temp = Temp::new("big-sitemap");
    let paths = || (0..50_001).map(|n| format!("/{n}"));
    // Each entry is a page that is written: the others are left out.
    let sitemap = Sitemap::new().entries(move || async move {
        Ok::<_, String>(paths().map(weave::SitemapEntry::new).collect())
    });
    let site = Site::new("https://example.com")
        .expect("an origin")
        .sitemap(sitemap);
    let app = base(&temp).site(site).route("/{n}", text).static_site(
        StaticSite::new().entries(move || async move { Ok::<_, String>(paths().collect()) }),
    );
    has(
        &problems(app, &temp).await,
        "/sitemap.xml",
        "more than one file",
    );
}

/// The text between `<meta http-equiv="content-security-policy" content="` and `">`.
fn policy(html: &str) -> &str {
    let start = "<meta http-equiv=\"content-security-policy\" content=\"";
    let from = html
        .find(start)
        .unwrap_or_else(|| panic!("no policy: {html}"))
        + start.len();
    let to = from + html[from..].find("\">").expect("the end of the tag");
    &html[from..to]
}

async fn scripted(_: PageRequest) -> View {
    view! {
        <Head>
            <script>"window.head = 1;"</script>
            <style>"p{color:red}"</style>
        </Head>
        <script>"window.body = 1;"</script>
    }
}

fn source(text: &str) -> String {
    format!("'sha256-{}'", STANDARD.encode(Sha256::digest(text)))
}

#[tokio::test]
async fn the_policy_is_a_meta_element_before_each_script() {
    // A layout with a charset after a script, one without a charset, and no
    // `<head>` at all.
    fn late(page: View) -> View {
        view! {
            <html lang="en">
                <head><script>"window.first = 1;"</script><meta charset="utf-8"/></head>
                <body>{page}</body>
            </html>
        }
    }
    fn none(page: View) -> View {
        view! { <html><head><title>"t"</title></head><body>{page}</body></html> }
    }
    fn bare(page: View) -> View {
        view! { <div>{page}</div> }
    }
    for (name, wrap, charset) in [
        ("usual", layout as fn(View) -> View, true),
        ("late", late, true),
        ("none", none, false),
        ("bare", bare, false),
    ] {
        let temp = Temp::new(&format!("csp-{name}"));
        let csp = Csp::new()
            .source("report-uri", "/reports")
            .source("sandbox", "allow-scripts");
        let app = base(&temp)
            .layout(wrap)
            .security(Security::new().csp(csp))
            .route("/", scripted);
        app.export(temp.join("out")).await.expect("the export");
        for file in ["index.html", "404.html"] {
            let html = temp.read(&format!("out/{file}"));
            assert_eq!(html.matches("content-security-policy").count(), 1, "{html}");
            let meta = html
                .find("<meta http-equiv=\"content-security-policy\"")
                .expect("the policy");
            for tag in ["<script", "<style", "<title"] {
                if let Some(at) = html.find(tag) {
                    assert!(meta < at, "{name}: {tag} is before the policy: {html}");
                }
            }
            if charset {
                assert_eq!(html.matches("charset=").count(), 1, "{html}");
                let at = html.find("<meta charset=\"utf-8\">").expect("the charset");
                assert!(at < meta && at < 1024, "{name}: {html}");
            }
            let value = policy(&html);
            assert!(
                value.contains("default-src &#39;self&#39;")
                    || value.contains("default-src 'self'"),
                "{value}"
            );
            assert!(value.contains("script-src"), "{value}");
            for removed in ["frame-ancestors", "report-uri", "sandbox"] {
                assert!(!value.contains(removed), "{value}");
            }
        }
        let html = temp.read("out/index.html");
        let value = policy(&html).replace("&#39;", "'");
        // Without a `<head>`, the items of `Head` are not written at all.
        let texts: &[&str] = if name == "bare" {
            &["window.body = 1;"]
        } else {
            assert!(value.contains(&source("p{color:red}")), "{value}");
            &["window.head = 1;", "window.body = 1;"]
        };
        for text in texts {
            assert!(html.contains(&format!("<script>{text}</script>")), "{html}");
            assert!(value.contains(&source(text)), "{value}");
        }
    }
}

/// The robots elements of a document.
fn robots(html: &str) -> Vec<&str> {
    html.match_indices("<meta name=")
        .filter_map(|(at, _)| {
            let tag = &html[at..at + html[at..].find('>')? + 1];
            (tag.contains("robots") || tag.contains("googlebot")).then_some(tag)
        })
        .collect()
}

#[tokio::test]
async fn noindex_of_a_page_or_of_the_site_stays_in_the_file() {
    let temp = Temp::new("noindex");
    let app = base(&temp)
        .route("/meta", |_: PageRequest| async {
            PageResult::from(view! { <p>"x"</p> }).meta(Metadata::new("t").noindex())
        })
        .route("/result", |_: PageRequest| async {
            PageResult::from(view! { <p>"x"</p> }).noindex()
        })
        .route("/crawler", |_: PageRequest| async {
            PageResult::from(view! { <p>"x"</p> }).header("x-robots-tag", "googlebot: noindex")
        })
        .route("/limit", |_: PageRequest| async {
            PageResult::from(view! { <p>"x"</p> }).header("x-robots-tag", "max-snippet:5")
        })
        .route("/plain", |_: PageRequest| async {
            view! { <p>"x"</p> }
        });
    app.export(temp.join("out")).await.expect("the export");
    let read = |name: &str| temp.read(&format!("out/{name}/index.html"));
    let noindex = "<meta name=\"robots\" content=\"noindex, nofollow\">";
    assert_eq!(
        robots(&read("meta")),
        ["<meta name=\"robots\" content=\"noindex\">"]
    );
    assert_eq!(robots(&read("result")), [noindex]);
    assert_eq!(
        robots(&read("crawler")),
        ["<meta name=\"googlebot\" content=\"noindex\">"]
    );
    assert_eq!(
        robots(&read("limit")),
        ["<meta name=\"robots\" content=\"max-snippet:5\">"]
    );
    assert!(robots(&read("plain")).is_empty());

    let temp = Temp::new("noindex-site");
    let site = Site::new("https://example.com")
        .expect("an origin")
        .indexable(false);
    let app = base(&temp).site(site).route("/", text);
    app.export(temp.join("out")).await.expect("the export");
    for file in ["index.html", "404.html"] {
        assert_eq!(robots(&temp.read(&format!("out/{file}"))), [noindex]);
    }
}

#[tokio::test]
async fn the_base_path_is_in_the_urls_and_not_in_the_folders() {
    for (name, nested) in [("base", false), ("nested", true)] {
        let temp = Temp::new(name);
        let site = Site::new("https://example.com")
            .expect("an origin")
            .sitemap(Sitemap::new().static_pages())
            .robots(Robots::new());
        let app = base(&temp)
            .site(site)
            .route("/", |request: PageRequest| async move {
                let href = request.href("/about");
                PageResult::from(view! { <a href=href>"About"</a> })
                    .meta(Metadata::new("Home").canonical("/"))
            })
            .route("/about", text);
        let app = if nested {
            app.base_path_nested("/app")
        } else {
            app.base_path("/app")
        };
        app.export(temp.join("out")).await.expect("the export");
        assert_eq!(
            names(&temp.join("out")),
            [
                ".nojekyll",
                "404.html",
                "about/index.html",
                "index.html",
                "robots.txt",
                "sitemap.xml"
            ]
        );
        let home = temp.read("out/index.html");
        assert!(home.contains("href=\"/app/about\""), "{home}");
        assert!(home.contains("href=\"https://example.com/app/\""), "{home}");
        assert!(home.contains("content=\"/app\""), "{home}");
        assert!(
            temp.read("out/sitemap.xml")
                .contains("https://example.com/app/about")
        );
        assert!(
            temp.read("out/robots.txt")
                .contains("https://example.com/app/sitemap.xml")
        );
    }
}

async fn suspended(_: PageRequest) -> View {
    async fn part() -> View {
        tokio::time::sleep(Duration::from_millis(30)).await;
        view! { <p>"the late part"</p> }
    }
    view! {
        <Suspense fallback="Loading" content={part()}/>
        <SwapProbe/>
    }
}

/// A package folder as `weave build` makes it.
fn package(temp: &Temp, hash: &str) {
    temp.write(&format!("pkg/{hash}/hello.js"), "js");
    temp.write(&format!("pkg/{hash}/hello_bg.wasm"), "wasm");
    temp.write(&format!("pkg/{hash}/snippets/x/inline.js"), "snippet");
    temp.write("pkg/1111111111111111/hello.js", "old");
    temp.write("pkg/1111111111111111/hello_bg.wasm", "old");
    temp.write(
        "pkg/weave-manifest.json",
        &format!("{{\"version\":1,\"package\":\"hello\",\"hash\":\"{hash}\",\"previous\":\"1111111111111111\"}}"),
    );
}

#[tokio::test]
async fn suspense_is_complete_and_two_exports_are_the_same() {
    let temp = Temp::new("twice");
    package(&temp, "0123456789abcdef");
    temp.write("public/style.css", "body{}");
    let make = || {
        base(&temp)
            .public_dir(temp.join("public"))
            .package("hello")
            .with_islands()
            .package_dir(temp.join("pkg"))
            .security(Security::new().csp(Csp::new().strict_style_attributes()))
            .route("/", suspended)
            .route("/other", suspended)
    };
    make().export(temp.join("one")).await.expect("the export");
    make().export(temp.join("two")).await.expect("the export");
    let one = files(&temp.join("one"));
    assert_eq!(one, files(&temp.join("two")));
    assert_eq!(
        one.keys()
            .filter(|name| name.starts_with("_weave/"))
            .collect::<Vec<_>>(),
        [
            "_weave/0123456789abcdef/hello.js",
            "_weave/0123456789abcdef/hello_bg.wasm",
            "_weave/0123456789abcdef/snippets/x/inline.js",
        ]
    );
    let html = temp.read("one/index.html");
    assert!(html.contains("the late part"), "{html}");
    assert!(!html.contains("Loading"), "{html}");
    assert!(!html.contains("weave-part"), "{html}");
    assert!(html.contains("/_weave/0123456789abcdef/hello.js"), "{html}");
}

#[tokio::test]
async fn package_brotli_files_are_copied_to_the_static_export() {
    let temp = Temp::new("brotli-package");
    package(&temp, "0123456789abcdef");
    for file in [
        "hello.js",
        "hello_bg.wasm",
        "snippets/x/inline.js",
    ] {
        temp.write(&format!("pkg/0123456789abcdef/{file}.br"), "br-bytes");
    }
    base(&temp)
        .package("hello")
        .with_islands()
        .package_dir(temp.join("pkg"))
        .route("/", text)
        .export(temp.join("site"))
        .await
        .expect("the export");
    let out = files(&temp.join("site"));
    assert_eq!(
        out.keys()
            .filter(|name| name.starts_with("_weave/"))
            .collect::<Vec<_>>(),
        [
            "_weave/0123456789abcdef/hello.js",
            "_weave/0123456789abcdef/hello.js.br",
            "_weave/0123456789abcdef/hello_bg.wasm",
            "_weave/0123456789abcdef/hello_bg.wasm.br",
            "_weave/0123456789abcdef/snippets/x/inline.js",
            "_weave/0123456789abcdef/snippets/x/inline.js.br",
        ]
    );
    for file in [
        "hello.js.br",
        "hello_bg.wasm.br",
        "snippets/x/inline.js.br",
    ] {
        assert_eq!(
            out[&format!("_weave/0123456789abcdef/{file}")],
            b"br-bytes",
            "{file}"
        );
    }
}

#[tokio::test]
async fn a_page_that_loads_a_package_without_a_manifest_is_a_problem() {
    let temp = Temp::new("no-manifest");
    temp.write("pkg/hello.js", "js");
    temp.write("pkg/hello_bg.wasm", "wasm");
    let app = base(&temp)
        .package("hello")
        .package_dir(temp.join("pkg"))
        .route("/", suspended);
    has(&problems(app, &temp).await, "/", "weave build");
}

#[tokio::test]
async fn middleware_runs_and_at_most_eight_pages_run_at_a_time() {
    let temp = Temp::new("eight");
    let running = Arc::new(AtomicUsize::new(0));
    let most = Arc::new(AtomicUsize::new(0));
    let paths: Vec<String> = (0..30).map(|n| format!("/p/{n}")).collect();
    let list: Vec<&str> = paths.iter().map(String::as_str).collect();
    let (now, max) = (Arc::clone(&running), Arc::clone(&most));
    let app = base(&temp)
        .route("/p/{name}", move |request: PageRequest| {
            let (now, max) = (Arc::clone(&now), Arc::clone(&max));
            async move {
                max.fetch_max(now.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(20)).await;
                now.fetch_sub(1, Ordering::SeqCst);
                let value = request.extension::<&'static str>().copied();
                view! { <p>{value.unwrap_or("none")}</p> }
            }
        })
        .middleware(|router| router.layer(axum::Extension("from the middleware")))
        .static_site(entries(&list));
    app.export(temp.join("out")).await.expect("the export");
    assert_eq!(most.load(Ordering::SeqCst), 8);
    assert!(
        temp.read("out/p/29/index.html")
            .contains("from the middleware")
    );
}

#[tokio::test]
async fn the_folder_must_be_empty_or_not_exist() {
    let temp = Temp::new("folder");
    let app = || base(&temp).route("/", text);

    temp.write("full/keep.txt", "mine");
    let error = app()
        .export(temp.join("full"))
        .await
        .expect_err("not empty");
    assert!(error.to_string().contains("not empty"), "{error}");
    assert_eq!(names(&temp.join("full")), ["keep.txt"]);

    temp.write("file", "mine");
    app().export(temp.join("file")).await.expect_err("a file");
    assert_eq!(temp.read("file"), "mine");

    fs::create_dir(temp.join("empty")).expect("a folder");
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(temp.join("empty"), temp.join("link")).expect("a link");
        let error = app().export(temp.join("link")).await.expect_err("a link");
        assert!(error.to_string().contains("symbolic link"), "{error}");
        assert!(names(&temp.join("empty")).is_empty());
    }
    app()
        .export(temp.join("empty"))
        .await
        .expect("an empty folder");
    app()
        .export(temp.join("new/deeper"))
        .await
        .expect("a new folder");
    assert!(temp.join("new/deeper/index.html").is_file());

    // The public files would be copied into themselves.
    temp.write("public/style.css", "body{}");
    let error = app()
        .public_dir(temp.join("public"))
        .export(temp.join("public/out"))
        .await
        .expect_err("inside public");
    assert!(error.to_string().contains("public"), "{error}");
    assert!(!temp.join("public/out").exists());
}

/// Runs the test `name` of this program again, with `case` in the environment,
/// and gives what it wrote to standard error.
fn child(name: &str, case: &str, envs: &[(&str, &Path)]) -> String {
    let mut command = Command::new(std::env::current_exe().expect("this program"));
    command
        .args(["--exact", name, "--nocapture"])
        .env("WEAVE_EXPORT_CASE", case)
        .env_remove("WEAVE_STATIC_DIR")
        .env_remove("WEAVE_DEV_BUILD");
    for (key, value) in envs {
        command.env(key, value);
    }
    let out = command.output().expect("the test runs");
    assert!(out.status.success(), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stdout).contains("1 passed"));
    String::from_utf8_lossy(&out.stderr).into_owned()
}

#[tokio::test]
async fn a_warning_says_what_a_static_host_does_not_have() {
    if std::env::var_os("WEAVE_EXPORT_CASE").is_some() {
        let temp = Temp::new("warnings-child");
        temp.write("public/style.css", "body{}");
        let site = Site::new("https://example.com")
            .expect("an origin")
            .indexable(false);
        let app = base(&temp)
            .public_dir(temp.join("public"))
            .site(site)
            .security(Security::new().csp(Csp::new().report_only()))
            .merge(axum::Router::new().route("/api", axum::routing::get(|| async { "x" })))
            .api(axum::Router::new().route("/api/x", axum::routing::get(|| async { "x" })))
            .server_fn(weave::ServerFnRoute::new(
                "/_weave/fn/x",
                |_, (): ()| async { Ok::<(), weave::ServerFnError>(()) },
            ))
            .route("/", |_: PageRequest| async {
                PageResult::from(view! { <p>"x"</p> })
                    .header("cache-control", "max-age=60")
                    .header("x-frame-options", "DENY")
                    .header("x-content-type-options", "nosniff")
            });
        app.export(temp.join("out")).await.expect("the export");
        let html = temp.read("out/index.html");
        assert!(!html.contains("content-security-policy"), "{html}");
        return;
    }
    let printed = child(
        "static_export::a_warning_says_what_a_static_host_does_not_have",
        "warnings",
        &[],
    );
    for part in [
        "routes of `App::merge`",
        "routes of `App::api`",
        "server functions",
        "/: the header `cache-control`",
        "/: the header `x-frame-options`",
        "report-only",
        "files of `public/`",
    ] {
        assert!(printed.contains(part), "{part}: {printed}");
    }
    // The value of the server is not the one of a page.
    assert!(!printed.contains("x-content-type-options"), "{printed}");
}

#[tokio::test]
async fn serve_exports_and_returns_when_the_variable_is_set() {
    if let Ok(case) = std::env::var("WEAVE_EXPORT_CASE") {
        let out = PathBuf::from(std::env::var_os("WEAVE_STATIC_DIR").expect("the folder"));
        let app = App::new()
            .public_dir(out.join("none"))
            .route("/", |_: PageRequest| async move {
                if std::env::var("WEAVE_EXPORT_CASE").as_deref() == Ok("fails") {
                    PageResult::NotFound
                } else {
                    PageResult::from(view! { <p>"served"</p> })
                }
            });
        let served = tokio::time::timeout(Duration::from_secs(20), weave::serve(app))
            .await
            .expect("serve returns");
        assert_eq!(served.is_err(), case == "fails", "{served:?}");
        assert_eq!(out.join("index.html").is_file(), case != "fails");
        return;
    }
    let temp = Temp::new("serve");
    let name = "static_export::serve_exports_and_returns_when_the_variable_is_set";
    let dev = Path::new("1");
    let printed = child(
        name,
        "works",
        &[
            ("WEAVE_STATIC_DIR", &temp.join("works")),
            ("WEAVE_DEV_BUILD", dev),
        ],
    );
    assert!(!printed.contains("listening"), "{printed}");
    assert!(!temp.read("works/index.html").contains("<script"));
    let printed = child(name, "fails", &[("WEAVE_STATIC_DIR", &temp.join("fails"))]);
    assert!(printed.contains("/: the status is 404"), "{printed}");
}

// The server sends the file of `public/` when a page has nothing for a path. An
// export must not take that file for the page.
#[tokio::test]
async fn a_page_without_content_does_not_take_a_public_file() {
    let temp = Temp::new("fallback");
    temp.write("public/logo.svg", "<svg/>");
    let app = base(&temp)
        .public_dir(temp.join("public"))
        .route("/{name}", |_: PageRequest| async { PageResult::NotFound })
        .static_site(entries(&["/logo.svg"]));
    has(
        &problems(app, &temp).await,
        "/logo.svg",
        "the status is 404",
    );
}

#[tokio::test]
async fn an_export_of_an_app_in_development_mode_has_no_reload_script() {
    let temp = Temp::new("dev-mode");
    let app = base(&temp).dev("7").route("/", text);
    app.export(temp.join("out")).await.expect("the export");
    let html = temp.read("out/index.html");
    assert!(!html.contains("<script"), "{html}");
}

#[cfg(unix)]
#[tokio::test]
async fn a_failed_write_removes_what_was_written_and_no_more() {
    use std::os::unix::fs::PermissionsExt as _;

    let temp = Temp::new("write-fails");
    temp.write("public/a.txt", "copied first");
    temp.write("public/b/locked.txt", "cannot be read");
    let locked = temp.join("public/b/locked.txt");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).expect("permissions");
    let app = || base(&temp).public_dir(temp.join("public")).route("/", text);

    fs::create_dir(temp.join("mine")).expect("a folder");
    let error = app()
        .export(temp.join("mine"))
        .await
        .expect_err("unreadable");
    assert!(error.to_string().contains("b/locked.txt"), "{error}");
    // The folder was there before, so it stays, and it is empty again.
    assert!(temp.join("mine").is_dir());
    assert!(
        fs::read_dir(temp.join("mine"))
            .expect("a folder")
            .next()
            .is_none()
    );

    app()
        .export(temp.join("new/out"))
        .await
        .expect_err("unreadable");
    assert!(
        !temp.join("new").exists(),
        "the folders that the export made are gone"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn a_circle_of_links_in_public_is_a_problem() {
    let temp = Temp::new("circle");
    fs::create_dir_all(temp.join("public/a")).expect("a folder");
    std::os::unix::fs::symlink(temp.join("public"), temp.join("public/a/back")).expect("a link");
    let app = base(&temp).public_dir(temp.join("public")).route("/", text);
    let found = problems(app, &temp).await;
    assert!(
        found.iter().any(|line| line.contains("cannot read it")),
        "{found:#?}"
    );
}

#[tokio::test]
async fn a_response_that_cannot_be_a_file_is_a_problem() {
    let temp = Temp::new("odd");
    let app = base(&temp)
        .route("/tag", |_: PageRequest| async {
            PageResult::from(view! { <p>"x"</p> }).header("x-robots-tag", "no\u{ef}ndex")
        })
        .route("/panics", text)
        .middleware(|router| {
            router.layer(axum::middleware::from_fn(
                |request: axum::extract::Request, next: axum::middleware::Next| async move {
                    assert_ne!(request.uri().path(), "/panics");
                    next.run(request).await
                },
            ))
        });
    let found = problems(app, &temp).await;
    has(&found, "/tag", "not text");
    has(&found, "/panics", "panicked");
}

#[tokio::test]
async fn a_name_that_is_too_long_with_html_is_a_problem() {
    let temp = Temp::new("long-html");
    let long = format!("/p/{}", "c".repeat(251));
    let app = base(&temp)
        .route("/p/{name}", text)
        .static_site(entries(&[&long]).html_files());
    has(&problems(app, &temp).await, &long, "longer than 255 bytes");
}

#[tokio::test]
async fn a_tag_with_a_bracket_in_a_value_does_not_hide_the_charset() {
    fn odd(page: View) -> View {
        view! {
            <html>
                <head data-a="x>y">
                    <meta name="n" content="a>b \" charset=no"/>
                    <meta charset="utf-8"/>
                </head>
                <body>{page}</body>
            </html>
        }
    }
    let temp = Temp::new("bracket");
    let app = base(&temp)
        .layout(odd)
        .security(Security::new().csp(Csp::new()))
        .route("/", text);
    app.export(temp.join("out")).await.expect("the export");
    let html = temp.read("out/index.html");
    assert!(
        html.contains("y\"><meta charset=\"utf-8\"><meta http-equiv=\"content-security-policy\""),
        "{html}"
    );
    assert_eq!(html.matches("<meta charset").count(), 1, "{html}");
}

#[tokio::test]
async fn the_sitemap_lists_only_what_is_written() {
    let temp = Temp::new("sitemap-written");
    temp.write("public/paper.pdf", "pdf");
    let site = Site::new("https://example.com")
        .expect("an origin")
        .sitemap(Sitemap::new().static_pages().entries(|| async {
            Ok::<_, String>(
                ["/blog/first", "/paper.pdf", "/blog/gone", "/account"]
                    .map(weave::SitemapEntry::new)
                    .to_vec(),
            )
        }));
    let app = base(&temp)
        .public_dir(temp.join("public"))
        .site(site)
        .route("/", text)
        .route("/about", text)
        .route("/account", text)
        .route("/blog/{slug}", text)
        .static_site(entries(&["/blog/first"]).exclude(&["/account"]));
    app.export(temp.join("out")).await.expect("the export");
    let sitemap = temp.read("out/sitemap.xml");
    let listed: Vec<&str> = sitemap
        .split("<loc>https://example.com")
        .skip(1)
        .filter_map(|rest| rest.split("</loc>").next())
        .collect();
    assert_eq!(
        listed,
        ["/", "/about", "/blog/first", "/paper.pdf"],
        "{sitemap}"
    );
}

#[tokio::test]
async fn a_part_that_fails_is_a_problem() {
    fn broken() -> View {
        let content = async { Err::<View, _>("the database is down") };
        view! { <Suspense fallback="wait" content={content}/> }
    }
    let temp = Temp::new("part-failed");
    let app = base(&temp)
        .route("/", text)
        .route("/part", |_: PageRequest| async {
            view! { <div>{broken()}</div> }
        })
        .route("/nested", |_: PageRequest| async {
            let content = async {
                view! { <div>{broken()}</div> }
            };
            view! { <Suspense fallback="wait" content={content}/> }
        })
        .not_found(|_: PageRequest| async { broken() });
    let found = problems(app, &temp).await;
    for path in ["/part", "/nested", "/404.html"] {
        has(&found, path, "a part failed");
    }
    assert_eq!(found.len(), 3, "{found:#?}");
}

#[tokio::test]
async fn a_document_without_a_charset_gets_one() {
    fn without(page: View) -> View {
        view! { <html><head><title>"T"</title></head><body>{page}</body></html> }
    }
    fn no_head(page: View) -> View {
        view! { <html><body>{page}</body></html> }
    }
    fn equivalent(page: View) -> View {
        view! {
            <html>
                <head><meta http-equiv="Content-Type" content="text/html; charset=utf-8"/></head>
                <body>{page}</body>
            </html>
        }
    }
    let temp = Temp::new("charset");
    let app = base(&temp)
        .layout(without)
        .route("/", text)
        .page("/bare", text, &[no_head])
        .page("/equivalent", text, &[equivalent]);
    app.export(temp.join("plain")).await.expect("the export");
    let html = temp.read("plain/index.html");
    assert!(html.contains("<head><meta charset=\"utf-8\">"), "{html}");

    let app = base(&temp)
        .layout(without)
        .security(Security::new().csp(Csp::new()))
        .route("/", text);
    app.export(temp.join("policy")).await.expect("the export");
    let html = temp.read("policy/index.html");
    assert!(
        html.contains("<head><meta charset=\"utf-8\"><meta http-equiv=\"content-security-policy\""),
        "{html}"
    );

    let app = base(&temp).layout(no_head).route("/", text);
    app.export(temp.join("bare")).await.expect("the export");
    let html = temp.read("bare/index.html");
    assert!(html.contains("<html><meta charset=\"utf-8\">"), "{html}");

    let app = base(&temp).layout(equivalent).route("/", text);
    app.export(temp.join("equivalent"))
        .await
        .expect("the export");
    let html = temp.read("equivalent/index.html");
    assert!(!html.contains("<meta charset"), "{html}");
}

#[tokio::test]
async fn a_policy_header_that_is_not_text_is_a_problem() {
    let temp = Temp::new("odd-policy");
    let app = base(&temp).route("/", |_: PageRequest| async {
        PageResult::from(view! { <p>"x"</p> })
            .header("content-security-policy", "default-src '\u{e9}'")
    });
    has(&problems(app, &temp).await, "/", "content-security-policy");
}
