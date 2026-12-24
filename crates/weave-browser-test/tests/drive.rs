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
<form action="/next"><input id="line" name="line"><input id="mail" type="email">
<input id="number" type="number"></form><textarea id="text"></textarea>
<p id="editable" contenteditable>abc</p><a id="again" href="/">Again</a>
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

/// A value that is wrong or empty would let a test pass without a check.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_value_is_complete_also_when_a_part_is_there_twice() {
    let (server, page) = open().await;
    page.goto(&server.url("/")).await;
    for (expression, value) in [
        (
            "(() => { const a = [1, 2], b = { k: 1 }; return { x: a, y: a, z: [b, b] }; })()",
            json!({ "x": [1, 2], "y": [1, 2], "z": [{ "k": 1 }, { "k": 1 }] }),
        ),
        (
            "({ gone: undefined, list: [undefined, NaN], there: 1 })",
            json!({ "list": [null, null], "there": 1 }),
        ),
        ("NaN", json!(null)),
        ("document.querySelectorAll('textarea')", json!({ "0": {} })),
        ("document.body", json!({})),
        ("() => 1", json!({})),
        ("({ run() {}, there: 1 })", json!({ "run": {}, "there": 1 })),
        (
            "[new Date(0), /a/, new Map([[1, 2]]), new Error('x')]",
            json!([{}, {}, {}, {}]),
        ),
    ] {
        assert_eq!(page.eval(expression).await, value, "{expression}");
    }
    let mut deep = page
        .eval("(() => { let v = 'end'; for (let i = 0; i < 50; i++) v = [v]; return v; })()")
        .await;
    for _ in 0..50 {
        deep = deep[0].take();
    }
    assert_eq!(deep, "end");
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
#[should_panic(expected = "circle.self = circle")]
async fn a_value_that_has_no_json_is_a_failure() {
    let (_server, page) = open().await;
    page.eval("(() => { const circle = {}; circle.self = circle; return circle; })()")
        .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
#[should_panic(expected = "part: Symbol")]
async fn a_part_that_has_no_json_is_a_failure() {
    let (_server, page) = open().await;
    page.eval("({ part: Symbol('x'), there: 1 })").await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_page_cannot_change_a_value() {
    let (_server, page) = open().await;
    page.eval("Object.prototype.toJSON = () => 'changed'; JSON.stringify = () => '\"changed\"'; 0")
        .await;
    assert_eq!(page.eval("({ a: [1] })").await, json!({ "a": [1] }));
}

/// The page can leave at any time after a click. Reading a value then gives
/// the one of the old page or of the new one, and no failure.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_value_can_be_read_while_the_page_leaves() {
    let (server, page) = open().await;
    page.goto(&server.url("/")).await;
    for _ in 0..15 {
        page.mark_window().await;
        page.click("#again").await;
        for _ in 0..8 {
            assert_eq!(page.eval("[1, { a: 2 }]").await, json!([1, { "a": 2 }]));
        }
        page.wait_for(
            "the new page",
            "!window.__weaveMark && document.readyState === 'complete'",
        )
        .await;
    }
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
async fn a_script_before_the_page_can_make_globals() {
    let (server, page) = open().await;
    page.run_before_load("var fromTest = 'a var'; function helper() { return 'a function'; }")
        .await;
    page.goto(&server.url("/")).await;
    page.expect(
        "both are there",
        "window.early === 'a var' && window.helper() === 'a function'",
    )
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

/// A form with one field and no other word, for example for a code.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_page_without_a_text_can_be_used() {
    const FIELD: &str = "<!doctype html><meta charset='utf-8'><link rel='icon' href='data:,'>\
        <input id='line'>";
    const BOX: &str = "<!doctype html><meta charset='utf-8'><link rel='icon' href='data:,'>\
        <input id='box' type='checkbox'>";
    let router = Router::new()
        .route("/", get(async || Html(FIELD)))
        .route("/box", get(async || Html(BOX)));
    let server = TestServer::start(router).await;
    let page = Page::open().await;
    for scripts in ["on", "off"] {
        if scripts == "off" {
            page.disable_javascript().await;
        }
        page.goto(&server.url("/box")).await;
        page.click("#box").await;
        page.expect("the click", "document.querySelector('#box').checked")
            .await;
        page.goto(&server.url("/")).await;
        page.click("#line").await;
        page.expect("the focus", "document.activeElement.id === 'line'")
            .await;
        page.type_into("#line", "123456").await;
        page.expect(
            "the text",
            "document.querySelector('#line').value === '123456'",
        )
        .await;
    }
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

/// Such a field does not say what is selected in it.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_field_of_any_type_can_be_filled_and_emptied() {
    let (server, page) = open().await;
    page.goto(&server.url("/")).await;
    for (field, text) in [("#mail", "a@b.c"), ("#number", "12")] {
        let value = format!("document.querySelector('{field}').value");
        page.type_into(field, text).await;
        assert_eq!(page.eval(&value).await, text);
        page.type_into(field, "").await;
        assert_eq!(page.eval(&value).await, "", "{field}");
    }
    page.click("#editable").await;
    let select = "getSelection().selectAllChildren(document.querySelector('#editable'))";
    for text in ["new", ""] {
        page.eval(select).await;
        page.insert_text(text).await;
        assert_eq!(
            page.eval("document.querySelector('#editable').textContent")
                .await,
            text
        );
    }
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn no_text_without_a_selection_changes_nothing() {
    let (server, page) = open().await;
    page.goto(&server.url("/")).await;
    page.type_into("#line", "abc").await;
    page.insert_text("").await;
    page.expect(
        "the text",
        "document.querySelector('#line').value === 'abc'",
    )
    .await;
}

/// A field can refuse a text before it is there.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_field_can_refuse_a_typed_text() {
    let (server, page) = open().await;
    page.goto(&server.url("/")).await;
    page.eval(
        "window.asked = []; \
         document.querySelector('#line').addEventListener('beforeinput', event => { \
             asked.push(event.isTrusted, event.inputType, event.data); event.preventDefault(); })",
    )
    .await;
    page.type_into("#line", "new").await;
    page.expect("no text", "document.querySelector('#line').value === ''")
        .await;
    assert_eq!(page.eval("asked").await, json!([true, "insertText", "new"]));
}

/// The whole text is one input. It presses no key, so a new line does not
/// send the form.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_typed_text_is_one_input_and_no_key() {
    let (server, page) = open().await;
    page.goto(&server.url("/")).await;
    page.mark_window().await;
    page.eval("window.inputs = 0; document.addEventListener('input', event => { if (event.isTrusted) inputs++; })")
        .await;
    page.type_into("#line", "a\nb").await;
    page.expect(
        "one line, one input and no key",
        "document.querySelector('#line').value === 'a b' && inputs === 1 && keys.length === 0",
    )
    .await;
    assert!(page.window_is_marked().await);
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
        ("Insert", "Insert", "Insert"),
        ("Delete", "Delete", "Delete"),
        ("F2", "F2", "F2"),
        ("Shift", "Shift", "ShiftLeft"),
        ("Control", "Control", "ControlLeft"),
        ("Alt", "Alt", "AltLeft"),
        ("Meta", "Meta", "MetaLeft"),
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
async fn delete_removes_the_character_after_the_caret() {
    let (server, page) = open().await;
    page.goto(&server.url("/")).await;
    page.type_into("#line", "abc").await;
    // On macOS, `Home` does not move the caret in Firefox.
    page.eval("document.querySelector('#line').setSelectionRange(0, 0)")
        .await;
    page.press("Delete").await;
    page.expect("the text", "document.querySelector('#line').value === 'bc'")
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

/// A person removes the file again.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn no_files_empty_the_field() {
    let (server, page) = open().await;
    page.goto(&server.url("/")).await;
    page.eval(
        "window.seen = []; for (const kind of ['input', 'change']) \
             document.querySelector('#files').addEventListener(kind, \
                 event => seen.push(kind + event.target.files.length)); 0",
    )
    .await;
    let file = std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml"));
    page.set_files("#files", &[file]).await;
    assert_eq!(
        page.eval("seen.splice(0)").await,
        json!(["input1", "change1"])
    );
    page.set_files("#files", &[]).await;
    assert_eq!(
        page.eval("seen.splice(0)").await,
        json!(["input0", "change0"])
    );
    assert_eq!(
        page.eval("document.querySelector('#files').files.length")
            .await,
        0
    );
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
