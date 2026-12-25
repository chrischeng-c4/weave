//! File uploads in a real browser, with and without the form script. Run with:
//! `cargo test -p weave-browser-test --test upload -- --include-ignored`

use std::path::PathBuf;

use weave::{App, Csp, PageRequest, PageResult, Security, View, view};
use weave_browser_test::{Page, PostRule, TestServer};

/// The most bytes of one file.
const FILE_LIMIT: usize = 2000;
/// The most bytes of a body.
const BODY_LIMIT: usize = 100_000;

fn form(rows: Vec<View>) -> View {
    view! {
        <html>
            <head><title>"Upload"</title></head>
            <body>
                <main>
                    <ul>{rows}</ul>
                    <form method="post" enctype="multipart/form-data">
                        <input name="title"/>
                        <input type="file" name="one"/>
                        <input type="file" name="many" multiple/>
                        <button type="submit" name="via" value="button">"Send"</button>
                    </form>
                </main>
            </body>
        </html>
    }
}

/// Forms whose buttons change how they are sent. The files are in the input
/// `one`.
fn buttons(rows: Vec<View>) -> View {
    view! {
        <html>
            <head><title>"Buttons"</title></head>
            <body>
                <main>
                    <ul>{rows}</ul>
                    <form method="post" enctype="Multipart/Form-Data" id="multi">
                        <input type="file" name="one"/>
                        <button type="submit" id="plain">"Send"</button>
                        <button type="submit" id="action" formaction="/other">"Other"</button>
                        <button type="submit" id="urlencoded" formenctype="application/x-www-form-urlencoded">"Names"</button>
                        <button type="submit" id="text" formenctype="text/plain">"Text"</button>
                        <button type="submit" id="get" formmethod="get">"Get"</button>
                        <button type="submit" id="blank" formtarget="_blank">"Blank"</button>
                    </form>
                    <form method="post" id="url">
                        <input type="file" name="one"/>
                        <input type="file" name="empty"/>
                        <button type="submit" id="names">"Names"</button>
                        <button type="submit" id="upload" formaction="/other" formenctype="MULTIPART/form-data">"Upload"</button>
                    </form>
                </main>
            </body>
        </html>
    }
}

/// What an action of the page of the buttons got.
async fn pressed(request: PageRequest) -> View {
    let mut rows = vec![view! { <li>{request.path().to_owned()}</li> }];
    for field in ["one", "empty"] {
        if let Some(value) = request.form(field) {
            rows.push(view! { <li>{format!("text {field} [{value}]")}</li> });
        }
        if let Some(file) = request.file(field) {
            let row = format!("file {field} {} {}", file.file_name(), file.bytes().len());
            rows.push(view! { <li>{row}</li> });
        }
    }
    buttons(rows)
}

async fn action(request: PageRequest) -> PageResult {
    let title = request.form("title").unwrap_or("-").to_owned();
    let via = request.form("via").unwrap_or("-").to_owned();
    let mut rows = vec![view! { <li>{format!("{title} {via}")}</li> }];
    for field in ["one", "many"] {
        for file in request.files(field) {
            let sum: u64 = file.bytes().iter().map(|byte| u64::from(*byte)).sum();
            let row = format!("{field} {} {} {sum}", file.file_name(), file.bytes().len());
            rows.push(view! { <li>{row}</li> });
        }
    }
    PageResult::from(form(rows))
}

fn app() -> App {
    App::new()
        .route("/", |_: PageRequest| async { form(Vec::new()) })
        .action("/", action)
        .route("/buttons", |_: PageRequest| async { buttons(Vec::new()) })
        .action("/buttons", pressed)
        .route("/other", |_: PageRequest| async { buttons(Vec::new()) })
        .action("/other", pressed)
        .file_limit(FILE_LIMIT)
        .body_limit(BODY_LIMIT)
        .security(Security::new().csp(Csp::new()))
}

/// Writes a file and gives its path.
fn file(name: &str, data: &[u8]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("weave-upload-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a folder");
    let path = dir.join(name);
    // Two tests can write the same file at the same time.
    let part = dir.join(format!("{name}.{:?}", std::thread::current().id()));
    std::fs::write(&part, data).expect("a file");
    std::fs::rename(&part, &path).expect("the file");
    path
}

async fn start(javascript: bool) -> (TestServer, Page) {
    let server = TestServer::start(app().into_router()).await;
    let page = Page::open().await;
    if !javascript {
        page.disable_javascript().await;
    }
    page.goto(&server.url("/")).await;
    page.mark_window().await;
    (server, page)
}

async fn expect_rows(page: &Page, rows: &str) {
    page.wait_for(
        "the rows",
        &format!(
            "[...document.querySelectorAll('li')].map(e => e.textContent).join('|') === '{rows}'"
        ),
    )
    .await;
}

async fn submit(page: &Page) {
    page.click("button").await;
}

async fn one_file(javascript: bool) {
    let (_server, page) = start(javascript).await;
    page.type_into("input[name=title]", "Milk").await;
    // Every byte value, so a text conversion would change the sum.
    let data: Vec<u8> = (0..=255).collect();
    page.set_files("input[name=one]", &[file("bytes.bin", &data)])
        .await;
    submit(&page).await;
    expect_rows(&page, "Milk button|one bytes.bin 256 32640").await;
    page.ensure(
        page.window_is_marked().await == javascript,
        "a full load only without JavaScript",
    )
    .await;
    page.ensure(page.posts().len() == 1, "one post").await;
    page.ensure(page.violations().is_empty(), "no violation")
        .await;
}

async fn many_files(javascript: bool) {
    let (_server, page) = start(javascript).await;
    page.set_files(
        "input[name=many]",
        &[file("a.txt", b"a"), file("empty.txt", b"")],
    )
    .await;
    submit(&page).await;
    // The input `one` is empty: it gives no file.
    expect_rows(&page, " button|many a.txt 1 97|many empty.txt 0 0").await;
    page.ensure(page.violations().is_empty(), "no violation")
        .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn one_file_is_sent_with_javascript() {
    one_file(true).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn one_file_is_sent_without_javascript() {
    one_file(false).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn many_files_are_sent_with_javascript() {
    many_files(true).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn many_files_are_sent_without_javascript() {
    many_files(false).await;
}

/// The script shows the status and keeps what the user put in.
async fn expect_kept(page: &Page, status: u16) {
    page.wait_for(
        "the error state",
        &format!("document.querySelector('form').getAttribute('data-weave-error') === '{status}'"),
    )
    .await;
    page.expect(
        "the text and the file stay",
        "document.querySelector('input[name=title]').value === 'Keep' \
         && document.querySelector('input[name=one]').files.length === 1 \
         && !document.querySelector('li')",
    )
    .await;
}

async fn fill_large(page: &Page, size: usize) {
    page.type_into("input[name=title]", "Keep").await;
    page.set_files(
        "input[name=one]",
        &[file(&format!("{size}.bin"), &vec![0; size])],
    )
    .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_file_over_its_limit_keeps_the_input_with_javascript() {
    let (_server, page) = start(true).await;
    fill_large(&page, FILE_LIMIT + 1).await;
    submit(&page).await;
    expect_kept(&page, 413).await;
}

#[tokio::test]
// Only Chromium until issue 235: Firefox gets a reset connection and no 413
// when the server answers before it read a body this large.
#[ignore = "needs Chromium"]
async fn a_body_over_its_limit_keeps_the_input_with_javascript() {
    let (_server, page) = start(true).await;
    fill_large(&page, BODY_LIMIT * 20).await;
    submit(&page).await;
    expect_kept(&page, 413).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_refused_origin_keeps_the_input_with_javascript() {
    let (_server, page) = start(true).await;
    fill_large(&page, 1).await;
    page.on_post(PostRule::Answer {
        status: 403,
        body: "no".to_owned(),
    });
    submit(&page).await;
    expect_kept(&page, 403).await;
}

async fn too_large_without_javascript(size: usize) {
    let (_server, page) = start(false).await;
    fill_large(&page, size).await;
    submit(&page).await;
    page.wait_for("the answer", "document.body.innerText.startsWith('413:')")
        .await;
    page.ensure(page.status() == Some(413), "the status 413")
        .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_file_over_its_limit_is_413_without_javascript() {
    too_large_without_javascript(FILE_LIMIT + 1).await;
}

#[tokio::test]
// Only Chromium until issue 235: Firefox gets a reset connection and no 413
// when the server answers before it read a body this large.
#[ignore = "needs Chromium"]
async fn a_body_over_its_limit_is_413_without_javascript() {
    too_large_without_javascript(BODY_LIMIT * 20).await;
}

/// Presses a button of a form with a chosen file, and waits for the rows.
async fn press(javascript: bool, form: &str, button: &str, rows: &str) {
    let (server, page) = start(javascript).await;
    page.goto(&server.url("/buttons")).await;
    page.mark_window().await;
    page.set_files(
        &format!("#{form} input[name=one]"),
        &[file("a b.txt", b"abc")],
    )
    .await;
    page.click(&format!("#{button}")).await;
    expect_rows(&page, rows).await;
    page.ensure(page.posts().len() == 1, "one post").await;
    page.ensure(
        page.window_is_marked().await == javascript,
        "a full load only without JavaScript",
    )
    .await;
    if javascript {
        let accept = page.posts()[0].header("accept").map(str::to_owned);
        page.ensure(accept.as_deref() == Some("text/html"), "accept: text/html")
            .await;
    }
}

/// Each button gives the same with and without JavaScript.
async fn both(form: &str, button: &str, rows: &str) {
    press(false, form, button, rows).await;
    press(true, form, button, rows).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn an_enctype_of_any_case_sends_the_file() {
    both("multi", "plain", "/buttons|file one a b.txt 3").await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_formaction_of_a_button_wins() {
    both("multi", "action", "/other|file one a b.txt 3").await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_urlencoded_formenctype_of_a_button_wins() {
    both("multi", "urlencoded", "/buttons|text one [a b.txt]").await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_multipart_formenctype_of_a_button_wins() {
    both("url", "upload", "/other|file one a b.txt 3").await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_urlencoded_form_sends_the_names_of_files() {
    both("url", "names", "/buttons|text one [a b.txt]|text empty []").await;
}

/// The script leaves these to the browser.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_button_that_the_script_cannot_follow_is_not_caught() {
    let (server, page) = start(true).await;
    page.goto(&server.url("/buttons")).await;
    // This listener comes after the one of the script. It records and stops
    // the submit.
    page.eval(
        "document.addEventListener('submit', e => { window.__caught = e.defaultPrevented; e.preventDefault() })",
    )
    .await;
    for button in ["text", "get", "blank"] {
        page.eval("window.__caught = null").await;
        page.click(&format!("#{button}")).await;
        page.wait_for("the submit", "window.__caught !== null")
            .await;
        page.expect(
            &format!("no catch of {button}"),
            "window.__caught === false",
        )
        .await;
    }
    page.ensure(page.posts().is_empty(), "no post").await;
}
