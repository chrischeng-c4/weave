//! `/form` and `/upload`: enhanced forms, both encodings, the focus after them
//! and a large file.

use std::path::PathBuf;

use weave_browser_test::{Page, Received, TestServer};

use crate::{browser, note, open};

/// The text of `#loaded`, once the script set it.
async fn loaded(page: &Page) -> String {
    page.wait_for(
        "the time of the load",
        "document.getElementById('loaded')?.textContent.startsWith('loaded at ')",
    )
    .await;
    let value = page
        .eval("document.getElementById('loaded').textContent")
        .await;
    value.as_str().expect("a text").to_owned()
}

/// The page did not load again since `mark_window`: its mark, and the time of
/// its load.
async fn same_page(page: &Page, time: &str) {
    page.ensure(page.window_is_marked().await, "no full page load")
        .await;
    page.ensure(loaded(page).await == time, "the same time of the load")
        .await;
}

fn posts(server: &TestServer, path: &str) -> Vec<Received> {
    let received = server.received().into_iter();
    received
        .filter(|sent| sent.method == "POST" && sent.path == path)
        .collect()
}

fn content_type(request: &Received) -> &str {
    request.header("content-type").expect("a content type")
}

/// Matrix: enhanced form, urlencoded, and the focus after it. An empty field
/// gives the error, and the focus goes to the field.
#[tokio::test]
#[ignore = "needs any browser"]
async fn an_empty_form_shows_the_error_at_the_focused_field() {
    let (server, page) = open("/form").await;
    let time = loaded(&page).await;
    page.mark_window().await;
    page.click("#send").await;
    page.wait_for("the error", "!!document.getElementById('message-error')")
        .await;
    page.expect(
        "the focus on the field with the error",
        "document.activeElement.id === 'message' \
         && document.activeElement.getAttribute('aria-invalid') === 'true' \
         && getComputedStyle(document.activeElement).outlineStyle === 'solid'",
    )
    .await;
    same_page(&page, &time).await;
    let sent = posts(&server, "/form");
    assert_eq!(sent.len(), 1);
    assert!(content_type(&sent[0]).starts_with("application/x-www-form-urlencoded"));
}

/// Matrix: enhanced form, urlencoded. A message is sent once, and the page
/// says so once without a load.
#[tokio::test]
#[ignore = "needs any browser"]
async fn a_message_is_sent_once_without_a_load() {
    let (server, page) = open("/form").await;
    let time = loaded(&page).await;
    page.mark_window().await;
    page.type_into("#message", "hello").await;
    page.click("#send").await;
    page.wait_for("the message", "!!document.getElementById('sent')")
        .await;
    page.expect(
        "the message once, at the address of the answer",
        "document.querySelectorAll('#sent').length === 1 && location.search === '?sent=1' \
         && document.activeElement.id === 'message' && document.activeElement.value === ''",
    )
    .await;
    same_page(&page, &time).await;
    assert_eq!(posts(&server, "/form").len(), 1);
}

const MIB: usize = 1024 * 1024;

/// A file of this size in the folder for temporary files. It is removed when
/// the value is dropped.
struct LargeFile(PathBuf);

impl LargeFile {
    fn new(mib: usize) -> Self {
        let name = format!("qualify-upload-{mib}-{}.jpg", std::process::id());
        let path = std::env::temp_dir().join(name);
        std::fs::write(&path, vec![0x5a; mib * MIB]).expect("a file");
        Self(path)
    }

    fn name(&self) -> String {
        let name = self.0.file_name().expect("a name");
        name.to_string_lossy().into_owned()
    }
}

/// Chooses the file in the field `#photo`.
///
/// Safari cannot read a file that safaridriver chooses: it has the name and the
/// size, and reads no byte (ADR 0029, decision 22). So there the page makes a
/// file with the same name, size and bytes. The form and the script of Weave
/// send it as they send a chosen one. A file from the disk is step M5.
async fn choose(page: &Page, file: &LargeFile, mib: usize) {
    if browser() != "safari" {
        page.set_files("#photo", std::slice::from_ref(&file.0))
            .await;
        return;
    }
    note(&format!(
        "not a file from the disk, the page makes {} with {mib} MiB (step M5)",
        file.name()
    ));
    page.eval(&format!(
        "(() => {{
            const data = new DataTransfer();
            data.items.add(new File([new Uint8Array({size}).fill(0x5a)], '{name}',
                {{ type: 'image/jpeg' }}));
            const field = document.getElementById('photo');
            field.files = data.files;
            field.dispatchEvent(new Event('input', {{ bubbles: true }}));
            field.dispatchEvent(new Event('change', {{ bubbles: true }}));
            return field.files[0].size;
        }})()",
        size = mib * MIB,
        name = file.name(),
    ))
    .await;
}

impl Drop for LargeFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Matrix: enhanced form, multipart and a file. The page shows the name and the
/// size of a file of 10 MiB, without a load.
#[tokio::test]
#[ignore = "needs any browser"]
async fn a_file_of_10_mib_is_sent_without_a_load() {
    let file = LargeFile::new(10);
    let (server, page) = open("/upload").await;
    let time = loaded(&page).await;
    page.mark_window().await;
    choose(&page, &file, 10).await;
    page.click("#send").await;
    page.wait_for("the answer", "!!document.getElementById('received')")
        .await;
    let answer = format!("Received: {}, {} bytes", file.name(), 10 * MIB);
    page.expect(
        "the name and the size",
        &format!("document.getElementById('received').textContent === '{answer}'"),
    )
    .await;
    same_page(&page, &time).await;
    let sent = posts(&server, "/upload");
    assert_eq!(sent.len(), 1);
    assert!(content_type(&sent[0]).starts_with("multipart/form-data"));
}

/// Matrix: enhanced form, multipart. A file over the limit is not sent, and the
/// page says so: the script of Weave only marks the form.
#[tokio::test]
#[ignore = "needs any browser"]
async fn a_file_over_the_limit_says_that_it_was_not_sent() {
    let file = LargeFile::new(21);
    let (_server, page) = open("/upload").await;
    loaded(&page).await;
    choose(&page, &file, 21).await;
    page.click("#send").await;
    page.wait_for(
        "the error",
        "!!document.querySelector('form[data-weave-error]')",
    )
    .await;
    let status = page
        .eval("document.querySelector('form').dataset.weaveError")
        .await;
    note(&format!("the status of the form over the limit: {status}"));
    if ["chromium", "firefox"].contains(&browser().as_str()) {
        page.expect(
            "the status",
            "document.querySelector('form').dataset.weaveError === '413'",
        )
        .await;
    }
    page.expect(
        "a text that says it",
        "getComputedStyle(document.querySelector('form'), '::after').content.includes('Not sent')",
    )
    .await;
}
