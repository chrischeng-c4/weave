//! What each driver can do: load, evaluate, click, type, press keys, choose
//! files and set the viewport. `WEAVE_BROWSER` chooses the browser.

use std::process::Command;
use std::time::{Duration, Instant};

use axum::Router;
use axum::http::header;
use axum::response::Html;
use axum::routing::get;
use serde_json::json;
use weave_browser_test::{Page, TestServer};

const HTML: &str = r#"<!doctype html><title>Drive</title>
<input id="line"><textarea id="text"></textarea>
<input id="files" type="file" multiple>
<button id="button">Button</button>
<script nonce="page">
  window.early = window.fromTest;
  window.clicks = [];
  document.getElementById("button").onclick = event => clicks.push(event.isTrusted);
  window.keys = [];
  for (const kind of ["keydown", "keyup"]) {
    document.addEventListener(kind, event => {
      if (event.isTrusted) keys.push(kind + " " + event.key + " " + event.code);
    });
  }
</script>"#;

/// A page with a policy that allows only its own script.
async fn open() -> (TestServer, Page) {
    let router = Router::new().route(
        "/",
        get(async || {
            (
                [(
                    header::CONTENT_SECURITY_POLICY,
                    "default-src 'none'; script-src 'nonce-page'",
                )],
                Html(HTML),
            )
        }),
    );
    let server = TestServer::start(router).await;
    let page = Page::open().await;
    (server, page)
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_page_loads_and_loads_again() {
    let (server, page) = open().await;
    page.goto(&server.url("/")).await;
    page.expect("the page", "document.title === 'Drive'").await;
    page.mark_window().await;
    assert!(page.window_is_marked().await);
    page.reload().await;
    assert!(!page.window_is_marked().await);
    page.wait_for(
        "a later value",
        "(window.count = (window.count || 0) + 1) > 3",
    )
    .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn an_expression_gives_its_value_as_json() {
    let (server, page) = open().await;
    page.goto(&server.url("/")).await;
    assert_eq!(
        page.eval("({ list: [1, 1.5, 'x', null, true], deep: { a: { b: { c: [2] } } } })")
            .await,
        json!({ "list": [1, 1.5, "x", null, true], "deep": { "a": { "b": { "c": [2] } } } })
    );
    assert_eq!(page.eval("undefined").await, json!(null));
    assert_eq!(page.eval("Promise.resolve('later')").await, json!("later"));
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
#[should_panic(expected = "nothingHere is not defined")]
async fn an_exception_is_a_failure_with_its_text() {
    let (_server, page) = open().await;
    page.eval("nothingHere.at").await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_page_has_the_focus() {
    let (server, page) = open().await;
    page.expect("the focus after the start", "document.hasFocus()")
        .await;
    page.goto(&server.url("/")).await;
    page.expect("the focus after a load", "document.hasFocus()")
        .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_script_runs_before_the_page_also_under_a_strict_policy() {
    let (server, page) = open().await;
    page.run_before_load("window.fromTest = 'first'").await;
    page.goto(&server.url("/")).await;
    page.expect("the script came first", "window.early === 'first'")
        .await;
    page.reload().await;
    page.expect("in each page", "window.early === 'first'")
        .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_click_is_trusted_and_comes_once() {
    let (server, page) = open().await;
    page.goto(&server.url("/")).await;
    page.click("#button").await;
    page.wait_for("the click", "clicks.length > 0").await;
    page.expect("one trusted click", "JSON.stringify(clicks) === '[true]'")
        .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn typed_text_replaces_the_old_one() {
    let (server, page) = open().await;
    page.goto(&server.url("/")).await;
    page.type_into("#line", "old").await;
    page.type_into("#line", "New é 中文 😀").await;
    assert_eq!(
        page.eval("document.querySelector('#line').value").await,
        "New é 中文 😀"
    );
    page.type_into("#text", "one\ntwo").await;
    assert_eq!(
        page.eval("document.querySelector('#text').value").await,
        "one\ntwo"
    );
    page.type_into("#line", "").await;
    assert_eq!(page.eval("document.querySelector('#line').value").await, "");
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_key_has_its_name_and_its_code() {
    let (server, page) = open().await;
    page.goto(&server.url("/")).await;
    page.click("#text").await;
    for (key, name, code) in [
        ("a", "a", "KeyA"),
        ("7", "7", "Digit7"),
        ("Space", " ", "Space"),
        ("Enter", "Enter", "Enter"),
        ("Backspace", "Backspace", "Backspace"),
        ("ArrowLeft", "ArrowLeft", "ArrowLeft"),
        ("ArrowUp", "ArrowUp", "ArrowUp"),
        ("ArrowRight", "ArrowRight", "ArrowRight"),
        ("ArrowDown", "ArrowDown", "ArrowDown"),
        ("Home", "Home", "Home"),
        ("End", "End", "End"),
        ("PageUp", "PageUp", "PageUp"),
        ("PageDown", "PageDown", "PageDown"),
        ("Escape", "Escape", "Escape"),
        ("Tab", "Tab", "Tab"),
    ] {
        page.eval("keys.length = 0").await;
        page.press(key).await;
        page.wait_for("the key", "keys.length === 2").await;
        assert_eq!(
            page.eval("keys").await,
            json!([
                format!("keydown {name} {code}"),
                format!("keyup {name} {code}")
            ])
        );
    }
    page.expect(
        "the text of the keys",
        "document.querySelector('#text').value === 'a7 '",
    )
    .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn files_are_chosen() {
    let (server, page) = open().await;
    page.goto(&server.url("/")).await;
    let folder = std::env::temp_dir().join(format!("weave-drive-{}", std::process::id()));
    std::fs::create_dir(&folder).unwrap();
    let paths = [folder.join("a.txt"), folder.join("b.txt")];
    for path in &paths {
        std::fs::write(path, "text").unwrap();
    }
    page.set_files("#files", &paths).await;
    let names = page
        .eval("[...document.querySelector('#files').files].map(file => file.name + file.size)")
        .await;
    std::fs::remove_dir_all(folder).unwrap();
    assert_eq!(names, json!(["a.txt4", "b.txt4"]));
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
#[should_panic(expected = "no element `#missing`")]
async fn files_need_an_element() {
    let (_server, page) = open().await;
    page.set_files("#missing", &[]).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_viewport_has_the_size_in_css_pixels() {
    let (server, page) = open().await;
    page.set_viewport(780, 450).await;
    page.goto(&server.url("/")).await;
    page.expect(
        "the width and the height",
        "innerWidth === 780 && innerHeight === 450",
    )
    .await;
    page.set_viewport(400, 700).await;
}

/// The processes of the browsers that this process started. The name of a
/// profile has the process id.
fn browsers() -> usize {
    let output = Command::new("ps")
        .args(["-A", "-ww", "-o", "command="])
        .output()
        .unwrap();
    let mine = format!("weave-browser-{}-", std::process::id());
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter(|line| line.contains(&mine))
        .count()
}

fn profiles() -> usize {
    let mine = format!("weave-browser-{}-", std::process::id());
    std::fs::read_dir(std::env::temp_dir())
        .unwrap()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().starts_with(&mine))
        .count()
}

/// A process of its own, so that the other tests have no browser in it.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_dropped_page_leaves_no_process_and_no_profile() {
    const CHILD: &str = "WEAVE_DROP_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let result = Command::new(std::env::current_exe().unwrap())
            .env(CHILD, "1")
            .args([
                "--exact",
                "--include-ignored",
                "a_dropped_page_leaves_no_process_and_no_profile",
            ])
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
        return;
    }
    let (server, page) = open().await;
    page.goto(&server.url("/")).await;
    // The browser starts more processes after the page is there.
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(browsers() > 0, "the browser runs");
    assert_eq!(profiles(), 1);
    drop(page);
    // A killed process can stay in the list for a moment.
    let end = Instant::now() + Duration::from_secs(5);
    while browsers() > 0 && Instant::now() < end {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!((browsers(), profiles()), (0, 0));
}
