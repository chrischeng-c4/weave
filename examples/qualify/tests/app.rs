//! What the app sends, without a browser: the version of `QUALIFY_VERSION`, the
//! limits of a body, and the links.

use std::process::Stdio;
use std::time::Duration;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{Method, Request, StatusCode, header};
use futures_util::stream;
use qualify::server::{Options, server};
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::net::TcpStream;
use tokio::process::{Child, Command};
use tokio::time::timeout;
use tower::ServiceExt as _;

fn router() -> Router {
    server(Options::default()).into_router()
}

/// The status and the body of a request without a network.
async fn send(request: Request<Body>) -> (StatusCode, String) {
    let response = router().oneshot(request).await.expect("an answer");
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 1 << 22)
        .await
        .expect("a body");
    (status, String::from_utf8_lossy(&bytes).into_owned())
}

async fn get(path: &str) -> (StatusCode, String) {
    send(Request::get(path).body(Body::empty()).expect("a request")).await
}

fn post(path: &str, content_type: &str, body: Body) -> Request<Body> {
    Request::builder()
        .method(Method::POST)
        .uri(path)
        .header(header::CONTENT_TYPE, content_type)
        .body(body)
        .expect("a request")
}

const FORM: &str = "application/x-www-form-urlencoded";
const MULTIPART: &str = "multipart/form-data; boundary=end";
const MIB: usize = 1024 * 1024;

/// A multipart body with one file of this size.
fn file(bytes: usize) -> Body {
    let mut body = b"--end\r\ncontent-disposition: form-data; name=\"photo\"; \
                     filename=\"a.jpg\"\r\ncontent-type: image/jpeg\r\n\r\n"
        .to_vec();
    body.resize(body.len() + bytes, b'x');
    body.extend_from_slice(b"\r\n--end--\r\n");
    Body::from(body)
}

#[tokio::test]
async fn only_the_upload_takes_more_than_1_mib() {
    for path in ["/form", "/cookies"] {
        let body = Body::from(format!("message={}", "x".repeat(2 * MIB)));
        let (status, _) = send(post(path, FORM, body)).await;
        assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE, "{path}");
    }
    // A body without a declared length is cut at the limit too.
    let parts = (0..3).map(|_| Ok::<_, std::io::Error>(vec![b'x'; MIB]));
    let chunked = Body::from_stream(stream::iter(parts));
    let (status, _) = send(post("/form", FORM, chunked)).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);

    let (status, page) = send(post("/upload", MULTIPART, file(19 * MIB))).await;
    assert_eq!(status, StatusCode::OK);
    assert!(page.contains(&format!("{} bytes", 19 * MIB)), "{page}");
    let (status, _) = send(post("/upload", MULTIPART, file(21 * MIB))).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
}

#[tokio::test]
async fn an_upload_without_a_file_is_an_error() {
    let empty = Body::from("--end--\r\n");
    let (status, page) = send(post("/upload", MULTIPART, empty)).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(page.contains("id=\"photo-error\""), "{page}");
}

#[tokio::test]
async fn each_page_is_linked_from_the_start_page_and_back() {
    let pages = [
        "/cookies", "/list", "/stream", "/form", "/upload", "/version",
    ];
    let (status, start) = get("/").await;
    assert_eq!(status, StatusCode::OK);
    for path in pages {
        assert!(start.contains(&format!("href=\"{path}\"")), "{path}");
        let (status, page) = get(path).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        assert!(page.contains("href=\"/\""), "{path}");
        assert!(page.contains("name=\"viewport\""), "{path}");
    }
}

/// The program as a person starts it, with these variables.
struct Started {
    address: String,
    // It is stopped when the value is dropped.
    _child: Child,
}

async fn start(version: Option<&str>) -> Started {
    let mut command = Command::new(env!("CARGO_BIN_EXE_qualify"));
    command
        .env("WEAVE_ADDR", "127.0.0.1:0")
        .env_remove("QUALIFY_VERSION")
        .env_remove("WEAVE_DEV_BUILD")
        .env_remove("WEAVE_STATIC_DIR")
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    if let Some(version) = version {
        command.env("QUALIFY_VERSION", version);
    }
    let mut child = command.spawn().expect("the program starts");
    let mut lines = BufReader::new(child.stderr.take().expect("standard error")).lines();
    let address = timeout(Duration::from_secs(30), async {
        while let Some(line) = lines.next_line().await.expect("a line") {
            if let Some((_, address)) = line.split_once("listening on http://") {
                return address.to_owned();
            }
        }
        panic!("the program stopped before it listened");
    })
    .await
    .expect("the program listens");
    // Keep the pipe open, so that a later message does not stop the program.
    tokio::spawn(async move { while let Ok(Some(_)) = lines.next_line().await {} });
    Started {
        address,
        _child: child,
    }
}

impl Started {
    /// The whole answer to a GET.
    async fn get(&self, path: &str) -> String {
        let mut stream = TcpStream::connect(&self.address)
            .await
            .expect("a connection");
        let request = format!(
            "GET {path} HTTP/1.1\r\nhost: {}\r\nconnection: close\r\n\r\n",
            self.address
        );
        stream
            .write_all(request.as_bytes())
            .await
            .expect("the request");
        let mut answer = Vec::new();
        timeout(Duration::from_secs(30), stream.read_to_end(&mut answer))
            .await
            .expect("an answer in time")
            .expect("the answer");
        String::from_utf8_lossy(&answer).into_owned()
    }
}

impl Started {
    /// The whole answer to a form that signs in.
    async fn sign_in(&self) -> String {
        let mut stream = TcpStream::connect(&self.address)
            .await
            .expect("a connection");
        let request = format!(
            "POST /cookies HTTP/1.1\r\nhost: {}\r\ncontent-type: {FORM}\r\n\
             content-length: 0\r\nconnection: close\r\n\r\n",
            self.address
        );
        stream
            .write_all(request.as_bytes())
            .await
            .expect("the request");
        let mut answer = Vec::new();
        timeout(Duration::from_secs(30), stream.read_to_end(&mut answer))
            .await
            .expect("an answer in time")
            .expect("the answer");
        String::from_utf8_lossy(&answer).into_owned()
    }
}

/// The `set-cookie` line of an answer.
fn set_cookie(answer: &str) -> &str {
    answer
        .lines()
        .find(|line| line.to_ascii_lowercase().starts_with("set-cookie: "))
        .unwrap_or_else(|| panic!("a cookie: {answer}"))
}

fn body(answer: &str) -> &str {
    answer.split_once("\r\n\r\n").expect("a body").1
}

#[tokio::test]
async fn qualify_version_sets_the_version_of_the_program() {
    for version in ["alpha", "beta"] {
        let app = start(Some(version)).await;
        let answer = app.get("/_weave/version.txt").await;
        assert_eq!(body(&answer), version, "{answer}");
    }
}

#[tokio::test]
async fn without_qualify_version_it_is_the_version_of_the_build() {
    let app = start(None).await;
    let answer = app.get("/_weave/version.txt").await;
    let version = body(&answer);
    assert!(
        version.len() == 16 && version.bytes().all(|byte| byte.is_ascii_hexdigit()),
        "{answer}"
    );
}

/// The test clock is not a part of the app that a person starts.
#[tokio::test]
async fn the_program_has_no_test_clock() {
    let app = start(Some("1")).await;
    let page = app.get("/version").await;
    assert!(page.starts_with("HTTP/1.1 200"), "{page}");
    assert!(!page.contains("clock.js"), "{page}");
    let answer = app.get("/qualify/clock.js").await;
    assert!(answer.starts_with("HTTP/1.1 404"), "{answer}");
}

/// Sessions without `Secure` are only for the tests: the program that a person
/// starts keeps the `Secure` cookie with the name `__Host-session`.
#[tokio::test]
async fn the_program_keeps_the_secure_session_cookie() {
    let app = start(None).await;
    let answer = app.sign_in().await;
    let cookie = set_cookie(&answer);
    assert!(cookie.contains(": __Host-session="), "{cookie}");
    assert!(cookie.contains("; Secure"), "{cookie}");
}

/// The option of the tests gives the cookie that Safari keeps on plain HTTP.
#[tokio::test]
async fn the_option_of_the_tests_takes_secure_from_the_session_cookie() {
    let app = server(Options {
        sessions_not_secure: true,
        ..Options::default()
    });
    let request = post("/cookies", FORM, Body::empty());
    let response = app.into_router().oneshot(request).await.expect("an answer");
    let cookie = response.headers()[header::SET_COOKIE]
        .to_str()
        .expect("a text");
    assert!(cookie.starts_with("session="), "{cookie}");
    assert!(!cookie.contains("Secure"), "{cookie}");
    assert!(cookie.contains("; SameSite=Lax"), "{cookie}");
}
