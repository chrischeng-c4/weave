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
#[ignore = "needs Chromium"]
async fn one_file_is_sent_with_javascript() {
    one_file(true).await;
}

#[tokio::test]
#[ignore = "needs Chromium"]
async fn one_file_is_sent_without_javascript() {
    one_file(false).await;
}

#[tokio::test]
#[ignore = "needs Chromium"]
async fn many_files_are_sent_with_javascript() {
    many_files(true).await;
}

#[tokio::test]
#[ignore = "needs Chromium"]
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
#[ignore = "needs Chromium"]
async fn a_file_over_its_limit_keeps_the_input_with_javascript() {
    let (_server, page) = start(true).await;
    fill_large(&page, FILE_LIMIT + 1).await;
    submit(&page).await;
    expect_kept(&page, 413).await;
}

#[tokio::test]
#[ignore = "needs Chromium"]
async fn a_body_over_its_limit_keeps_the_input_with_javascript() {
    let (_server, page) = start(true).await;
    fill_large(&page, BODY_LIMIT * 20).await;
    submit(&page).await;
    expect_kept(&page, 413).await;
}

#[tokio::test]
#[ignore = "needs Chromium"]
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
#[ignore = "needs Chromium"]
async fn a_file_over_its_limit_is_413_without_javascript() {
    too_large_without_javascript(FILE_LIMIT + 1).await;
}

#[tokio::test]
#[ignore = "needs Chromium"]
async fn a_body_over_its_limit_is_413_without_javascript() {
    too_large_without_javascript(BODY_LIMIT * 20).await;
}
