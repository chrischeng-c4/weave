//! File uploads: `multipart/form-data` in form actions (ADR 0016).

use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::body::{Body, Bytes};
use axum::http::header::CONTENT_SECURITY_POLICY;
use axum::http::{HeaderMap, Request, StatusCode};
use http_body_util::BodyExt;
use tower::ServiceExt;
use weave::{App, Csp, PageRequest, PageResult, Security, view};

const BOUNDARY: &str = "XyZ-boundary-42";

/// What an action saw of one file.
#[derive(Clone, Debug, PartialEq)]
struct Seen {
    field: &'static str,
    name: String,
    kind: Option<String>,
    bytes: Vec<u8>,
}

#[derive(Default)]
struct Log {
    runs: usize,
    title: Option<String>,
    tags: Vec<String>,
    files: Vec<Seen>,
    one: Option<Seen>,
}

type Shared = Arc<Mutex<Log>>;

fn seen(field: &'static str, file: &weave::UploadedFile) -> Seen {
    Seen {
        field,
        name: file.file_name().to_owned(),
        kind: file.content_type().map(str::to_owned),
        bytes: file.bytes().to_vec(),
    }
}

async fn action(request: PageRequest) -> PageResult {
    let log = request.state::<Shared>().expect("the log");
    let mut log = log.lock().expect("the log");
    log.runs += 1;
    log.title = request.form("title").map(str::to_owned);
    log.tags = request
        .form_all("tag")
        .into_iter()
        .map(str::to_owned)
        .collect();
    log.one = request.file("doc").map(|file| seen("doc", file));
    log.files = ["doc", "photo", "title"]
        .into_iter()
        .flat_map(|field| {
            request
                .files(field)
                .into_iter()
                .map(move |file| seen(field, file))
        })
        .collect();
    PageResult::from(view! { <p>"ok"</p> })
}

fn app(log: &Shared) -> App {
    App::new()
        .state(Arc::clone(log))
        .route("/", |_: PageRequest| async {
            view! { <html><head></head><body><form method="post" enctype="multipart/form-data"><input type="file" name="doc"/></form></body></html> }
        })
        .action("/", action)
}

// ---- building a body ----

fn part(out: &mut Vec<u8>, head: &str, data: &[u8]) {
    out.extend_from_slice(format!("--{BOUNDARY}\r\n{head}\r\n\r\n").as_bytes());
    out.extend_from_slice(data);
    out.extend_from_slice(b"\r\n");
}

fn text(out: &mut Vec<u8>, name: &str, value: &str) {
    part(
        out,
        &format!("Content-Disposition: form-data; name=\"{name}\""),
        value.as_bytes(),
    );
}

fn file(out: &mut Vec<u8>, name: &str, filename: &str, kind: &str, data: &[u8]) {
    part(
        out,
        &format!(
            "Content-Disposition: form-data; name=\"{name}\"; filename=\"{filename}\"\r\nContent-Type: {kind}"
        ),
        data,
    );
}

fn end(mut out: Vec<u8>) -> Vec<u8> {
    out.extend_from_slice(format!("--{BOUNDARY}--\r\n").as_bytes());
    out
}

fn kind() -> String {
    format!("multipart/form-data; boundary={BOUNDARY}")
}

async fn send(app: App, headers: &[(&str, &str)], body: Body) -> (StatusCode, HeaderMap, String) {
    let mut request = Request::builder().method("POST").uri("/");
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let response = app
        .into_router()
        .oneshot(request.body(body).expect("a request"))
        .await
        .expect("the router does not fail");
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("a body")
        .to_bytes();
    (
        status,
        headers,
        String::from_utf8_lossy(&bytes).into_owned(),
    )
}

async fn upload(app: App, body: Vec<u8>) -> (StatusCode, String) {
    let (status, _, body) = send(app, &[("content-type", &kind())], Body::from(body)).await;
    (status, body)
}

/// Sends the body and gives the status and what the action saw.
async fn run(body: Vec<u8>) -> (StatusCode, Log) {
    let log = Shared::default();
    let (status, _) = upload(app(&log), body).await;
    let seen = std::mem::take(&mut *log.lock().expect("the log"));
    (status, seen)
}

/// The action must not run.
async fn refused(app: App, log: &Shared, body: Vec<u8>, status: StatusCode) -> String {
    let (got, answer) = upload(app, body).await;
    assert_eq!(got, status, "{answer}");
    assert_eq!(log.lock().expect("the log").runs, 0, "the action ran");
    answer
}

async fn bad(body: impl Into<Vec<u8>>) {
    let log = Shared::default();
    refused(app(&log), &log, body.into(), StatusCode::BAD_REQUEST).await;
}

// ---- what an action gets ----

#[tokio::test]
async fn one_file_with_text_fields() {
    let mut body = Vec::new();
    text(&mut body, "title", "Héllo\r\nworld");
    file(&mut body, "doc", "a.txt", "text/plain", b"abc");
    let (status, log) = run(end(body)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(log.title.as_deref(), Some("Héllo\r\nworld"));
    let doc = Seen {
        field: "doc",
        name: "a.txt".into(),
        kind: Some("text/plain".into()),
        bytes: b"abc".to_vec(),
    };
    assert_eq!(log.one, Some(doc.clone()));
    assert_eq!(log.files, vec![doc], "a text field is not a file");
}

#[tokio::test]
async fn repeated_names_keep_the_order() {
    let mut body = Vec::new();
    text(&mut body, "tag", "a");
    file(&mut body, "doc", "1", "text/plain", b"one");
    text(&mut body, "tag", "b");
    file(&mut body, "doc", "2", "text/plain", b"two");
    file(&mut body, "photo", "3", "image/png", b"three");
    let (status, log) = run(end(body)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(log.tags, ["a", "b"]);
    let names: Vec<&str> = log.files.iter().map(|file| file.name.as_str()).collect();
    assert_eq!(names, ["1", "2", "3"]);
    assert_eq!(log.one.expect("a file").name, "1", "the first one");
}

#[tokio::test]
async fn binary_bytes_are_the_same() {
    let mut data: Vec<u8> = (0..=255).collect();
    data.extend_from_slice(b"\r\n\r\n--\r\n--XyZ-boundary-4\r\n-");
    data.extend((0..=255).rev());
    let mut body = Vec::new();
    file(&mut body, "doc", "b.bin", "application/octet-stream", &data);
    let (status, log) = run(end(body)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(log.one.expect("a file").bytes, data);
}

#[tokio::test]
async fn an_empty_file_input_gives_no_file() {
    let mut body = Vec::new();
    file(&mut body, "doc", "", "application/octet-stream", b"");
    let (status, log) = run(end(body)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(log.one, None);
    assert!(log.files.is_empty());
    assert_eq!(log.tags, Vec::<String>::new());
}

#[tokio::test]
async fn an_empty_chosen_file_and_bytes_without_a_name_are_files() {
    let mut body = Vec::new();
    file(&mut body, "doc", "empty.txt", "text/plain", b"");
    file(&mut body, "photo", "", "text/plain", b"x");
    let (status, log) = run(end(body)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(log.files.len(), 2);
    assert_eq!(log.files[0].name, "empty.txt");
    assert!(log.files[0].bytes.is_empty());
    assert_eq!(log.files[1].name, "");
}

#[tokio::test]
async fn a_form_without_fields() {
    let (status, log) = run(end(Vec::new())).await;
    assert_eq!((status, log.runs), (StatusCode::OK, 1));
}

#[tokio::test]
async fn a_file_name_is_given_as_sent() {
    for name in [
        "../../etc/passwd",
        "/root/.ssh/id",
        "C:\\dir\\a.txt",
        "a\tb",
        "a%22b%0D%0A",
        "héllo 檔案.txt",
        "a; name=other",
        "\u{85}\u{202e}x",
    ] {
        let mut body = Vec::new();
        file(&mut body, "doc", name, "text/plain", b"x");
        let (status, log) = run(end(body)).await;
        assert_eq!(status, StatusCode::OK, "{name:?}");
        assert_eq!(log.one.expect("a file").name, name);
    }
}

#[tokio::test]
async fn a_file_without_a_type_has_none() {
    let mut body = Vec::new();
    part(
        &mut body,
        "Content-Disposition: form-data; name=\"doc\"; filename=\"a\"",
        b"x",
    );
    let (status, log) = run(end(body)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(log.one.expect("a file").kind, None);
}

#[tokio::test]
async fn a_clone_of_the_request_does_not_copy_a_file() {
    let log = Shared::default();
    let app = app(&log).action("/", |request: PageRequest| async move {
        let copy = request.clone();
        let same = request.file("doc").expect("a file").bytes().as_ptr()
            == copy.file("doc").expect("a file").bytes().as_ptr();
        let debug = format!("{:?}", request.file("doc").expect("a file"));
        view! { <p>{format!("{same} {}", debug.contains("secret"))}</p> }
    });
    let mut body = Vec::new();
    file(&mut body, "doc", "a", "text/plain", b"secret");
    let (status, answer) = upload(app, end(body)).await;
    assert_eq!(status, StatusCode::OK);
    assert!(answer.contains("true false"), "{answer}");
}

#[tokio::test]
async fn the_type_of_the_body_has_any_case_and_a_quoted_boundary() {
    let log = Shared::default();
    let mut body = Vec::new();
    text(&mut body, "title", "t");
    let kind = format!("Multipart/Form-Data; charset=UTF-8; boundary=\"{BOUNDARY}\"");
    let (status, _, _) = send(app(&log), &[("content-type", &kind)], Body::from(end(body))).await;
    assert_eq!(status, StatusCode::OK);
}

// ---- the order: origin, content type, body ----

fn never() -> Body {
    Body::from_stream(futures_util::stream::pending::<Result<Bytes, std::io::Error>>())
}

#[tokio::test]
async fn the_origin_and_the_type_are_checked_before_the_body_is_read() {
    let log = Shared::default();
    let cross = [
        ("content-type", kind()),
        ("sec-fetch-site", "cross-site".into()),
    ];
    let cross: Vec<(&str, &str)> = cross.iter().map(|(n, v)| (*n, v.as_str())).collect();
    let no_boundary = [("content-type", "multipart/form-data")];
    let other = [("content-type", "multipart/mixed; boundary=x")];
    for (headers, status) in [
        (&cross[..], StatusCode::FORBIDDEN),
        (&no_boundary[..], StatusCode::BAD_REQUEST),
        (&other[..], StatusCode::UNSUPPORTED_MEDIA_TYPE),
    ] {
        // The body never comes: an answer shows that nothing waited for it.
        let answer =
            tokio::time::timeout(Duration::from_secs(5), send(app(&log), headers, never()))
                .await
                .expect("an answer without the body");
        assert_eq!(answer.0, status, "{headers:?}");
    }
    assert_eq!(log.lock().expect("the log").runs, 0);
}

#[tokio::test]
async fn a_slow_multipart_body_is_408() {
    let log = Shared::default();
    let app = app(&log).timeout(Duration::from_millis(50));
    let (status, _, _) = send(app, &[("content-type", &kind())], never()).await;
    assert_eq!(status, StatusCode::REQUEST_TIMEOUT);
    assert_eq!(log.lock().expect("the log").runs, 0);
}

// ---- limits: exactly at and one above ----

#[tokio::test]
async fn the_body_limit() {
    let mut body = Vec::new();
    file(&mut body, "doc", "a", "text/plain", &[b'x'; 100]);
    let body = end(body);
    let log = Shared::default();
    let (status, _) = upload(app(&log).body_limit(body.len()), body.clone()).await;
    assert_eq!(status, StatusCode::OK);
    let log = Shared::default();
    let small = app(&log).body_limit(body.len() - 1);
    refused(small, &log, body, StatusCode::PAYLOAD_TOO_LARGE).await;
}

#[tokio::test]
async fn the_file_limit() {
    let body = |size: usize| {
        let mut body = Vec::new();
        text(&mut body, "title", "a text field is longer than the limit");
        file(&mut body, "doc", "first", "text/plain", &[b'a'; 8]);
        file(
            &mut body,
            "doc",
            "s3cret-name",
            "text/plain",
            &vec![b'q'; size],
        );
        end(body)
    };
    let log = Shared::default();
    let (status, _) = upload(app(&log).file_limit(8), body(8)).await;
    assert_eq!(status, StatusCode::OK);
    let log = Shared::default();
    let small = app(&log).file_limit(8);
    let answer = refused(small, &log, body(9), StatusCode::PAYLOAD_TOO_LARGE).await;
    assert!(
        !answer.contains("s3cret") && !answer.contains("qqq"),
        "{answer}"
    );
}

#[tokio::test]
async fn the_part_limit() {
    let body = |parts: usize| {
        let mut body = Vec::new();
        for index in 0..parts {
            // Files, text fields and empty file inputs all count.
            match index % 3 {
                0 => text(&mut body, "tag", ""),
                1 => file(&mut body, "doc", "a", "text/plain", b""),
                _ => file(&mut body, "doc", "", "text/plain", b""),
            }
        }
        end(body)
    };
    let log = Shared::default();
    let (status, _) = upload(app(&log).part_limit(3), body(3)).await;
    assert_eq!(status, StatusCode::OK);
    let log = Shared::default();
    let small = app(&log).part_limit(3);
    refused(small, &log, body(4), StatusCode::PAYLOAD_TOO_LARGE).await;
    // The limit at the start.
    let log = Shared::default();
    assert_eq!(upload(app(&log), body(1000)).await.0, StatusCode::OK);
    let log = Shared::default();
    refused(app(&log), &log, body(1001), StatusCode::PAYLOAD_TOO_LARGE).await;
    let log = Shared::default();
    refused(app(&log), &log, body(9000), StatusCode::PAYLOAD_TOO_LARGE).await;
}

// ---- bodies that are not good ----

#[tokio::test]
async fn a_body_that_is_not_multipart_is_400() {
    for body in [
        "",
        "title=a",
        "--other\r\n\r\n--other--\r\n",
        "--XyZ-boundary-42",
        "--XyZ-boundary-42\r\n",
        "--XyZ-boundary-42 \t \r",
        "--XyZ-boundary-42garbage",
        "--XyZ-boundary-42\r\nContent-Disposition: form-data; name=\"a\"",
    ] {
        bad(body).await;
    }
}

#[tokio::test]
async fn every_cut_of_a_body_is_400() {
    let mut body = Vec::new();
    text(&mut body, "title", "secret-value");
    file(&mut body, "doc", "a", "text/plain", b"data\r\n--");
    let body = end(body);
    // The last CRLF is not needed.
    for length in 0..body.len() - 2 {
        let log = Shared::default();
        let answer = refused(
            app(&log),
            &log,
            body[..length].to_vec(),
            StatusCode::BAD_REQUEST,
        )
        .await;
        assert!(!answer.contains("secret"), "{answer}");
    }
}

#[tokio::test]
async fn a_part_with_a_bad_header_is_400() {
    for head in [
        "",
        "Content-Type: text/plain",
        "Content-Disposition: form-data",
        "Content-Disposition: form-data; filename=\"a\"",
        "Content-Disposition: form-data; name=\"a\"; filename=\"b\\\"",
        "Content-Disposition: form-data; name=\"a\"; filename=\"b\u{1}c\"",
        "Content-Disposition: form-data; name=\"a\"; filename=\"b",
        "not a header",
    ] {
        let mut body = Vec::new();
        part(&mut body, head, b"x");
        bad(end(body)).await;
    }
    // More headers than the parser takes.
    let mut body = Vec::new();
    let many = "X-A: 1\r\n".repeat(40);
    part(
        &mut body,
        &format!("{many}Content-Disposition: form-data; name=\"a\""),
        b"x",
    );
    bad(end(body)).await;
}

#[tokio::test]
async fn text_that_is_not_utf_8_is_400() {
    let mut body = Vec::new();
    part(
        &mut body,
        "Content-Disposition: form-data; name=\"title\"",
        &[0xff, 0xfe],
    );
    bad(end(body)).await;
    let mut body =
        b"--XyZ-boundary-42\r\nContent-Disposition: form-data; name=\"doc\"; filename=\"".to_vec();
    body.extend_from_slice(&[0xff, b'"']);
    body.extend_from_slice(b"\r\n\r\nx\r\n");
    bad(end(body)).await;
}

/// The most bytes of the header block of one part, with its empty line.
const HEADER_LIMIT: usize = 16 * 1024;

/// A file part whose header block has `length` bytes.
fn with_header_of(out: &mut Vec<u8>, length: usize, data: &[u8]) {
    let start = "Content-Disposition: form-data; name=\"doc\"; filename=\"";
    let name = "n".repeat(length - start.len() - "\"\r\n\r\n".len());
    part(out, &format!("{start}{name}\""), data);
}

#[tokio::test]
async fn the_header_of_a_part_has_a_limit() {
    for (length, status) in [
        (HEADER_LIMIT, StatusCode::OK),
        (HEADER_LIMIT + 1, StatusCode::BAD_REQUEST),
    ] {
        // In the first part, and in a later one.
        for before in [false, true] {
            let mut body = Vec::new();
            if before {
                text(&mut body, "title", "t");
            }
            with_header_of(&mut body, length, b"x");
            let (got, log) = run(end(body)).await;
            assert_eq!(got, status, "{length} {before}");
            assert_eq!(log.runs, usize::from(status == StatusCode::OK));
        }
    }
    let long = "n".repeat(500_000);
    let mut body = Vec::new();
    file(&mut body, "doc", &long, "text/plain", b"x");
    bad(end(body)).await;
    let parameters = "; a=b".repeat(4000);
    let mut body = Vec::new();
    file(
        &mut body,
        "doc",
        "a",
        &format!("text/plain{parameters}"),
        b"x",
    );
    bad(end(body)).await;
    // Without an end.
    bad(format!("--XyZ-boundary-42\r\nX-A: {long}")).await;
}

#[tokio::test]
async fn the_content_of_a_file_is_not_read_as_a_header() {
    let long = "h".repeat(HEADER_LIMIT * 4);
    let data =
        format!("--XyZ-boundary-4\r\nContent-Disposition: {long}\r\n\r\n\r\n{long}\r\n--\r\n\r\n");
    let mut body = b"a preamble\r\n\r\n".to_vec();
    file(&mut body, "doc", "a", "text/plain", data.as_bytes());
    text(&mut body, "title", &long);
    let (status, log) = run(end(body)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(log.one.expect("a file").bytes, data.as_bytes());
    assert_eq!(log.title.expect("a title").len(), long.len());
}

#[tokio::test]
async fn space_after_a_boundary_is_not_a_header() {
    let spaces = " \t".repeat(HEADER_LIMIT);
    let body = format!(
        "--XyZ-boundary-42{spaces}\r\nContent-Disposition: form-data; name=\"title\"\r\n\r\nt\r\n"
    );
    let (status, log) = run(end(body.into_bytes())).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(log.title.as_deref(), Some("t"));
}

/// A boundary ends a part only after a line break.
#[tokio::test]
async fn a_boundary_without_a_line_break_is_the_data_of_a_file() {
    let data = format!("a--{BOUNDARY}b\n--{BOUNDARY}\r--{BOUNDARY}");
    let mut body = Vec::new();
    file(&mut body, "doc", "a", "text/plain", data.as_bytes());
    let (status, log) = run(end(body)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(log.one.expect("a file").bytes, data.as_bytes());
}

/// The names of the text fields and the files that the action saw.
async fn names(disposition: &str) -> (StatusCode, String) {
    let log = Shared::default();
    let app = app(&log).action("/", |request: PageRequest| async move {
        let mut seen = Vec::new();
        for name in ["doc", "title", "a;filename", "a; name=b", "a\"b", "q"] {
            if request.form(name).is_some() {
                seen.push(format!("text {name}"));
            }
            if let Some(file) = request.file(name) {
                seen.push(format!("file {name} {}", file.file_name()));
            }
        }
        view! { <p>{format!("[{}]", seen.join("|"))}</p> }
    });
    let mut body = Vec::new();
    part(
        &mut body,
        &format!("Content-Disposition: {disposition}"),
        b"x",
    );
    upload(app, end(body)).await
}

#[tokio::test]
async fn a_disposition_that_can_be_read_two_ways_is_400() {
    for disposition in [
        "form-data; filename=\"x; name=title\"; name=\"doc\"",
        "form-data; name=\"title; filename=zz\"",
        "form-data; name=\"doc\"; name=\"title\"",
        "form-data; name=\"doc\"; filename=\"a\"; filename=\"b\"",
        "form-data; name=\"doc\"; filename*=UTF-8''a",
        "form-data; name=\"doc\"; FileName=\"a\"",
        "form-data; name=\"doc\"; filename=a b",
        "form-data; name=\"doc\"x",
    ] {
        let (status, body) = names(disposition).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{disposition}: {body}");
    }
}

#[tokio::test]
async fn the_dispositions_of_clients_are_read() {
    for (disposition, seen) in [
        ("form-data; name=\"a;filename\"", "text a;filename"),
        ("form-data; name=\"a; name=b\"", "text a; name=b"),
        (
            "form-data; name=\"doc\"; filename=\"x; name=title\"",
            "file doc x; name=title",
        ),
        (
            "form-data; name=\"doc\"; filename=\"a;filename=b\"",
            "file doc a;filename=b",
        ),
        ("form-data; name=doc; filename=a.txt", "file doc a.txt"),
        ("form-data; name=\"a\\\"b\"", "text a\"b"),
    ] {
        let (status, body) = names(disposition).await;
        assert_eq!(status, StatusCode::OK, "{disposition}: {body}");
        assert!(body.contains(&format!("[{seen}]")), "{disposition}: {body}");
    }
}

#[tokio::test]
async fn a_nested_multipart_body_is_the_bytes_of_a_file() {
    let inner = "--inner\r\n\r\ny\r\n--inner--";
    let mut body = Vec::new();
    file(
        &mut body,
        "doc",
        "a",
        "multipart/mixed; boundary=inner",
        inner.as_bytes(),
    );
    let (status, log) = run(end(body)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(log.one.expect("a file").bytes, inner.as_bytes());
    // Content must not hold the delimiter of the body (RFC 2046).
    let mut body = Vec::new();
    let cut = format!("x\r\n--{BOUNDARY}y");
    file(&mut body, "doc", "a", "text/plain", cut.as_bytes());
    bad(end(body)).await;
}

#[tokio::test]
async fn a_boundary_has_1_to_70_bytes() {
    for (length, status) in [
        (0, StatusCode::BAD_REQUEST),
        (1, StatusCode::OK),
        (70, StatusCode::OK),
        (71, StatusCode::BAD_REQUEST),
    ] {
        let log = Shared::default();
        let boundary = "b".repeat(length);
        let kind = format!("multipart/form-data; boundary=\"{boundary}\"");
        let body = format!("--{boundary}--\r\n");
        let (got, _, _) = send(app(&log), &[("content-type", &kind)], Body::from(body)).await;
        assert_eq!(got, status, "{length}");
    }
}

// ---- the form script ----

#[tokio::test]
async fn a_page_with_a_multipart_form_has_the_script_and_its_hash() {
    let log = Shared::default();
    let app = app(&log).security(Security::new().csp(Csp::new()));
    let request = Request::builder().uri("/").body(Body::empty()).expect("ok");
    let response = app.into_router().oneshot(request).await.expect("an answer");
    let policy = response.headers()[CONTENT_SECURITY_POLICY]
        .to_str()
        .expect("text")
        .to_owned();
    let bytes = response.into_body().collect().await.expect("ok").to_bytes();
    let body = String::from_utf8_lossy(&bytes);
    assert!(body.contains("__weaveForms"), "{body}");
    assert!(policy.contains("'sha256-"), "{policy}");
}

// ---- a urlencoded body with many fields ----

#[tokio::test]
async fn a_urlencoded_form_has_at_most_10_000_fields() {
    const FORM: (&str, &str) = ("content-type", "application/x-www-form-urlencoded");
    let fields = |count: usize| vec!["tag=a"; count].join("&");
    for (body, status, tags) in [
        (fields(10_000), StatusCode::OK, 10_000),
        // Empty pieces are not fields.
        (
            format!("&&{}&&&", fields(10_000).replace('&', "&&")),
            StatusCode::OK,
            10_000,
        ),
        (fields(10_001), StatusCode::PAYLOAD_TOO_LARGE, 0),
        (
            vec!["a"; 500_000].join("&"),
            StatusCode::PAYLOAD_TOO_LARGE,
            0,
        ),
    ] {
        let log = Shared::default();
        let (got, _, _) = send(app(&log), &[FORM], Body::from(body)).await;
        assert_eq!(got, status);
        let log = log.lock().expect("the log");
        assert_eq!((log.runs, log.tags.len()), (usize::from(tags > 0), tags));
    }
}

// ---- the log of a refusal ----

const CHILD: &str = "WEAVE_TEST_REFUSALS";

/// Posts that are refused, each with a secret in a name or a value.
async fn refusals() {
    let log = Shared::default();
    let mut large = Vec::new();
    file(&mut large, "s3cret", "s3cret", "text/plain", b"s3cret");
    let mut text_bytes = Vec::new();
    part(
        &mut text_bytes,
        "Content-Disposition: form-data; name=\"s3cret\"",
        b"s3cret\xff",
    );
    let mut two = Vec::new();
    text(&mut two, "s3cret", "s3cret");
    text(&mut two, "s3cret", "s3cret");
    let mut long = Vec::new();
    file(&mut long, "doc", &"s3cret".repeat(3000), "text/plain", b"x");
    let mut twice = Vec::new();
    part(
        &mut twice,
        "Content-Disposition: form-data; name=\"s3cret\"; name=\"s3cret\"",
        b"s3cret",
    );
    upload(app(&log).file_limit(1), end(large.clone())).await;
    upload(app(&log).part_limit(1), end(two)).await;
    upload(app(&log), end(text_bytes)).await;
    upload(app(&log), end(long)).await;
    upload(app(&log), end(twice)).await;
    upload(app(&log), large).await;
    let no_boundary = [("content-type", "multipart/form-data; s3cret=1")];
    send(app(&log), &no_boundary, Body::from("s3cret")).await;
    let form = [("content-type", "application/x-www-form-urlencoded")];
    let many = vec!["s3cret=1"; 10_001].join("&");
    send(app(&log), &form, Body::from(many)).await;
}

#[tokio::test]
async fn the_log_of_a_refusal_has_only_fixed_text_and_the_path() {
    if std::env::var_os(CHILD).is_some() {
        refusals().await;
        return;
    }
    // The server writes with `eprintln!`, so a second process reads it.
    let output = std::process::Command::new(std::env::current_exe().expect("this program"))
        .args([
            "--exact",
            "upload::the_log_of_a_refusal_has_only_fixed_text_and_the_path",
            "--nocapture",
        ])
        .env(CHILD, "1")
        .output()
        .expect("the test program runs");
    let written = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{written}");
    let lines: Vec<&str> = written
        .lines()
        .filter(|line| line.starts_with("weave:"))
        .collect();
    let expected = [
        "413: a file is too large",
        "413: the form has too many parts",
        "400: a text field is not UTF-8",
        "400: the body is not valid multipart/form-data",
        "400: the body is not valid multipart/form-data",
        "400: the body is not valid multipart/form-data",
        "400: the body is not valid multipart/form-data",
        "413: the form has too many fields",
    ]
    .map(|why| format!("weave: /: the post is refused: {why}"));
    assert_eq!(lines, expected);
    assert!(!written.contains("s3cret"), "{written}");
}
