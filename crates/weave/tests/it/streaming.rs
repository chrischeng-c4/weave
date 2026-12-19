//! Streaming SSR with `<Suspense>` (ADR 0018), over real TCP connections.
//!
//! A gate says when the content of a boundary is ready, so no test depends on
//! how long a sleep takes.

use std::io::Write as _;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use hello::islands::swap::{SwapProbe, SwapProbeProps};
use sha2::{Digest as _, Sha256};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use weave::{App, Csp, Head, HeadProps, Security, Suspense, SuspenseProps, View, view};

/// How long a test waits for something that must happen.
pub(crate) const PATIENCE: Duration = Duration::from_secs(10);

/// Holds the content of boundaries until the test opens it, and counts the
/// futures that were started and the ones that were dropped.
#[derive(Clone)]
struct Gate {
    open: Arc<watch::Sender<bool>>,
    started: Arc<watch::Sender<usize>>,
    dropped: Arc<watch::Sender<usize>>,
}

struct OnDrop(Arc<watch::Sender<usize>>);

impl Drop for OnDrop {
    fn drop(&mut self) {
        self.0.send_modify(|count| *count += 1);
    }
}

impl Gate {
    fn new() -> Self {
        Self {
            open: Arc::new(watch::Sender::new(false)),
            started: Arc::new(watch::Sender::new(0)),
            dropped: Arc::new(watch::Sender::new(0)),
        }
    }

    fn release(&self) {
        self.open.send_replace(true);
    }

    /// The content: `<p id="{id}">done {id}</p>` when the gate is open.
    fn content(&self, id: &'static str) -> impl Future<Output = View> + Send + 'static + use<> {
        let gate = self.clone();
        async move {
            gate.wait().await;
            view! { <p id=id>"done "{id}</p> }
        }
    }

    async fn wait(&self) {
        let _dropped = OnDrop(Arc::clone(&self.dropped));
        self.started.send_modify(|count| *count += 1);
        let mut open = self.open.subscribe();
        open.wait_for(|open| *open).await.expect("the gate lives");
    }

    async fn wait_for_dropped(&self, count: usize) {
        let mut dropped = self.dropped.subscribe();
        tokio::time::timeout(PATIENCE, dropped.wait_for(|now| *now >= count))
            .await
            .expect("the futures are dropped")
            .expect("the gate lives");
    }
}

pub(crate) async fn start(app: App) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
    let address = listener.local_addr().expect("an address");
    let router = app.into_router();
    tokio::spawn(async move { axum::serve(listener, router).await.expect("serves") });
    address
}

/// One HTTP/1.1 exchange that is read piece by piece.
pub(crate) struct Answer {
    stream: TcpStream,
    raw: Vec<u8>,
}

impl Answer {
    pub(crate) async fn request(address: SocketAddr, head: &str) -> Self {
        let mut stream = TcpStream::connect(address).await.expect("connects");
        stream
            .write_all(format!("{head}connection: close\r\n\r\n").as_bytes())
            .await
            .expect("sends");
        Self {
            stream,
            raw: Vec::new(),
        }
    }

    pub(crate) async fn get(address: SocketAddr, path: &str, encoding: &str) -> Self {
        let accept = if encoding.is_empty() {
            String::new()
        } else {
            format!("accept-encoding: {encoding}\r\n")
        };
        Self::request(
            address,
            &format!("GET {path} HTTP/1.1\r\nhost: test\r\n{accept}"),
        )
        .await
    }

    /// Reads once. `false` at the end of the connection.
    pub(crate) async fn read(&mut self) -> bool {
        let mut buffer = vec![0; 1 << 16];
        let count = tokio::time::timeout(PATIENCE, self.stream.read(&mut buffer))
            .await
            .unwrap_or_else(|_| panic!("no more bytes arrive; so far:\n{}", self.body()))
            .expect("reads");
        self.raw.extend_from_slice(&buffer[..count]);
        count > 0
    }

    /// The status line and the headers, in lower case names, when they are here.
    pub(crate) fn head(&self) -> Option<(String, usize)> {
        let end = self.raw.windows(4).position(|w| w == b"\r\n\r\n")?;
        Some((
            String::from_utf8_lossy(&self.raw[..end]).into_owned(),
            end + 4,
        ))
    }

    pub(crate) fn header(&self, name: &str) -> String {
        let (head, _) = self.head().expect("the headers are here");
        head.lines()
            .filter_map(|line| line.split_once(": "))
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map_or_else(String::new, |(_, value)| value.to_owned())
    }

    /// The body that is here now, without chunks and without compression.
    pub(crate) fn body(&self) -> String {
        let Some((_, start)) = self.head() else {
            return String::new();
        };
        let mut rest = &self.raw[start..];
        let mut bytes = Vec::new();
        if self.header("transfer-encoding") == "chunked" {
            while let Some(line) = rest.windows(2).position(|w| w == b"\r\n") {
                let size = std::str::from_utf8(&rest[..line]).expect("a chunk size");
                let size = usize::from_str_radix(size, 16).expect("a hex size");
                rest = &rest[line + 2..];
                if size == 0 || rest.len() < size + 2 {
                    bytes.extend_from_slice(&rest[..size.min(rest.len())]);
                    break;
                }
                bytes.extend_from_slice(&rest[..size]);
                rest = &rest[size + 2..];
            }
        } else {
            bytes.extend_from_slice(rest);
        }
        let bytes = match self.header("content-encoding").as_str() {
            "gzip" => {
                let mut out = flate2::write::GzDecoder::new(Vec::new());
                out.write_all(&bytes).expect("gzip");
                out.flush().expect("gzip");
                out.get_ref().clone()
            }
            "br" => {
                let mut out = brotli::DecompressorWriter::new(Vec::new(), 1 << 20);
                out.write_all(&bytes).expect("brotli");
                out.flush().expect("brotli");
                out.get_ref().clone()
            }
            _ => bytes,
        };
        String::from_utf8_lossy(&bytes).into_owned()
    }

    /// Reads until the body holds `needle`.
    pub(crate) async fn until(&mut self, needle: &str) -> String {
        loop {
            let body = self.body();
            if body.contains(needle) {
                return body;
            }
            assert!(self.read().await, "the end without {needle:?}:\n{body}");
        }
    }

    /// The whole body.
    async fn all(mut self) -> (Self, String) {
        while self.read().await {}
        let body = self.body();
        (self, body)
    }
}

async fn whole(app: App, path: &str) -> (Answer, String) {
    Answer::get(start(app).await, path, "").await.all().await
}

fn document(body: View) -> View {
    view! { <html><head><title>"T"</title></head><body>{body}</body></html> }
}

/// `/` with one boundary that waits for the gate, in the middle of the page.
fn slow(gate: &Gate) -> App {
    let gate = gate.clone();
    App::new().route("/", move |_| {
        let content = gate.content("late");
        async move {
            document(view! {
                <h1>"Frame"</h1>
                <Suspense fallback="Loading" content={content}/>
                <footer>"After"</footer>
            })
        }
    })
}

#[tokio::test]
async fn the_frame_arrives_before_the_slow_part() {
    for encoding in ["", "gzip", "br"] {
        let gate = Gate::new();
        let address = start(slow(&gate)).await;
        let mut answer = Answer::get(address, "/", encoding).await;
        let first = answer.until("<footer>After</footer>").await;
        assert_eq!(answer.header("content-encoding"), encoding);
        assert_eq!(answer.header("content-length"), "", "{encoding}");
        assert!(
            first.contains(
                "<h1>Frame</h1><weave-suspense style=\"display:contents\" data-weave-id=\""
            ),
            "{first}"
        );
        assert!(first.contains(">Loading</weave-suspense>"), "{first}");
        assert!(
            !first.contains("done late") && !first.contains("</body>"),
            "{first}"
        );

        gate.release();
        let (_, whole) = answer.all().await;
        let id = whole
            .split("data-weave-id=\"")
            .nth(1)
            .unwrap()
            .split('"')
            .next()
            .unwrap();
        assert!(
            whole.contains(&format!("<weave-part hidden data-weave-id=\"{id}\"><p id=\"late\">done late</p></weave-part><script>")),
            "{whole}"
        );
        assert!(whole.contains("<noscript><style>"), "{whole}");
        assert!(
            whole.ends_with("</style></noscript></body></html>"),
            "{whole}"
        );
        assert_eq!(whole.matches("</body>").count(), 1, "{whole}");
    }
}

#[tokio::test]
async fn parts_arrive_in_the_order_in_which_they_finish() {
    let (one, two) = (Gate::new(), Gate::new());
    let gates = (one.clone(), two.clone());
    let app = App::new().route("/", move |_| {
        let (a, b) = (gates.0.content("one"), gates.1.content("two"));
        async move {
            document(view! {
                <Suspense fallback="1" content={a}/>
                <Suspense fallback="2" content={b}/>
            })
        }
    });
    let mut answer = Answer::get(start(app).await, "/", "").await;
    answer.until(">2</weave-suspense>").await;
    two.release();
    let body = answer.until("done two").await;
    assert!(!body.contains("done one"), "{body}");
    one.release();
    let (_, body) = answer.all().await;
    assert!(body.find("done two") < body.find("done one"), "{body}");
    // Each part has the same script.
    // The other script of the page is the form script.
    let mut scripts = scripts(&body);
    scripts.retain(|script| !script.contains("__weaveForms"));
    assert_eq!(scripts.len(), 2);
    assert_eq!(scripts[0], scripts[1]);
}

/// The text of each inline `<script>` of a body.
fn scripts(body: &str) -> Vec<String> {
    texts(body, "script")
}

fn texts(body: &str, tag: &str) -> Vec<String> {
    body.split(&format!("<{tag}"))
        .skip(1)
        .filter_map(|rest| {
            let rest = &rest[rest.find('>')? + 1..];
            Some(rest[..rest.find(&format!("</{tag}>"))?].to_owned())
        })
        .collect()
}

fn hash(text: &str) -> String {
    format!("'sha256-{}'", STANDARD.encode(Sha256::digest(text)))
}

fn directive<'a>(policy: &'a str, name: &str) -> &'a str {
    policy
        .split("; ")
        .find(|part| part.split(' ').next() == Some(name))
        .unwrap_or_default()
}

/// The answer is complete: one document with a length, and no script of a part.
fn assert_one_document(answer: &Answer, body: &str) {
    assert_eq!(
        answer.header("content-length"),
        body.len().to_string(),
        "{body}"
    );
    assert!(
        !body.contains("<weave-part") && !body.contains("data-weave-id"),
        "{body}"
    );
    assert!(
        !body.contains("<script") && !body.contains("<noscript"),
        "{body}"
    );
}

#[tokio::test]
async fn content_that_is_ready_at_once_is_one_document() {
    let app = App::new()
        .security(Security::new().csp(Csp::new()))
        .route("/", |_| async {
            document(view! {
                <Suspense fallback="Loading" content={async { view! { <p>"now"</p> } }}/>
                <Suspense fallback="Loading" content={async {}}/>
            })
        });
    let (answer, body) = whole(app, "/").await;
    assert!(
        body.contains(
            "<weave-suspense style=\"display:contents\"><p>now</p></weave-suspense>\
         <weave-suspense style=\"display:contents\"></weave-suspense>"
        ),
        "{body}"
    );
    assert_one_document(&answer, &body);
    let policy = answer.header("content-security-policy");
    assert!(!policy.contains("sha256"), "{policy}");
}

#[tokio::test]
async fn late_content_can_be_empty() {
    let gate = Gate::new();
    let held = gate.clone();
    let app = App::new().route("/", move |_| {
        let gate = held.clone();
        async move {
            document(
                view! { <Suspense fallback="Loading" content={async move { gate.wait().await }}/> },
            )
        }
    });
    let mut answer = Answer::get(start(app).await, "/", "").await;
    answer.until("Loading").await;
    gate.release();
    let (_, body) = answer.all().await;
    assert!(body.contains("\"></weave-part><script>"), "{body}");
}

#[tokio::test]
async fn a_part_can_hold_boundaries() {
    let (outer, inner) = (Gate::new(), Gate::new());
    let gates = (outer.clone(), inner.clone());
    let app = App::new().route("/", move |_| {
        let (outer, inner) = (gates.0.clone(), gates.1.content("inner"));
        async move {
            document(view! {
                <Suspense fallback="outer" content={async move {
                    outer.wait().await;
                    view! {
                        <Suspense fallback="never" content={async { "ready inside" }}/>
                        <Suspense fallback="inner waits" content={inner}/>
                    }
                }}/>
            })
        }
    });
    let mut answer = Answer::get(start(app).await, "/", "").await;
    answer.until("outer").await;
    outer.release();
    let body = answer.until("inner waits").await;
    assert!(
        body.contains("ready inside") && !body.contains("never"),
        "{body}"
    );
    inner.release();
    let (_, body) = answer.all().await;
    assert_eq!(body.matches("<weave-part ").count(), 2, "{body}");
    assert!(body.find("inner waits") < body.find("done inner"), "{body}");
}

#[tokio::test]
async fn many_boundaries_all_arrive() {
    let gate = Gate::new();
    let held = gate.clone();
    let app = App::new().route("/", move |_| {
        let gate = held.clone();
        async move {
            let list: Vec<View> = (0..100)
                .map(|n| {
                    let gate = gate.clone();
                    view! {
                        <Suspense fallback="-" content={async move {
                            gate.wait().await;
                            format!("item {n};")
                        }}/>
                    }
                })
                .collect();
            document(view! { <div>{list}</div> })
        }
    });
    let mut answer = Answer::get(start(app).await, "/", "br").await;
    answer.until("</div>").await;
    gate.release();
    let (_, body) = answer.all().await;
    for n in 0..100 {
        assert!(body.contains(&format!("item {n};")), "{n}");
    }
}

/// Waits one poll, so the content arrives as a part.
async fn later<T>(value: T) -> T {
    tokio::task::yield_now().await;
    value
}

async fn fails() -> Result<View, String> {
    later(Err("secret-reason".to_owned())).await
}

async fn panics() -> View {
    later(()).await;
    panic!("secret-panic")
}

async fn never() -> View {
    std::future::pending().await
}

#[tokio::test]
async fn a_failed_boundary_shows_its_error_and_keeps_the_reason_private() {
    let app = App::new()
        .timeout(Duration::from_millis(300))
        .route("/", |_| async {
            document(view! {
                <Suspense fallback="a" content={fails()} error="broke"/>
                <Suspense fallback="b" content={panics()} error={view! { <em>"panicked"</em> }}/>
                <Suspense fallback="c" content={never()}/>
                <Suspense fallback="d" content={async { Err::<View, _>("secret-early") }}/>
                <Suspense fallback="e" content={later("fine")}/>
            })
        });
    let (answer, body) = whole(app, "/").await;
    assert!(answer.head().unwrap().0.starts_with("HTTP/1.1 200"));
    assert!(body.contains(">broke</weave-part>"), "{body}");
    assert!(body.contains("<em>panicked</em></weave-part>"), "{body}");
    assert!(body.contains(">fine</weave-part>"), "{body}");
    assert_eq!(
        body.matches("This part could not be loaded.").count(),
        2,
        "{body}"
    );
    assert!(!body.contains("secret"), "{body}");
    assert!(body.ends_with("</body></html>"), "{body}");
}

#[tokio::test]
async fn without_a_time_limit_a_boundary_waits() {
    let gate = Gate::new();
    let address = start(slow(&gate).timeout(None)).await;
    let mut answer = Answer::get(address, "/", "").await;
    answer.until("Loading").await;
    gate.release();
    let (_, body) = answer.all().await;
    assert!(body.contains("done late"), "{body}");
}

#[tokio::test]
async fn without_streaming_the_answer_is_one_document() {
    let gate = Gate::new();
    let address = start(slow(&gate).streaming(false)).await;
    let answer = Answer::get(address, "/", "").await;
    let mut started = gate.started.subscribe();
    started.wait_for(|count| *count == 1).await.unwrap();
    gate.release();
    let (answer, body) = answer.all().await;
    assert!(body.contains("<weave-suspense style=\"display:contents\"><p id=\"late\">done late</p></weave-suspense><footer>"), "{body}");
    assert_one_document(&answer, &body);
}

#[tokio::test]
async fn a_head_request_and_a_client_that_leaves_stop_the_work() {
    for streaming in [true, false] {
        let gate = Gate::new();
        let address = start(slow(&gate).timeout(None).streaming(streaming)).await;
        let answer = Answer::request(address, "HEAD / HTTP/1.1\r\nhost: test\r\n").await;
        let (answer, body) = answer.all().await;
        assert!(answer.head().unwrap().0.starts_with("HTTP/1.1 200"));
        assert_eq!(body, "");
        assert_eq!(answer.header("content-length"), "");
        gate.wait_for_dropped(1).await;
    }
    for encoding in ["", "gzip"] {
        let gate = Gate::new();
        let address = start(slow(&gate).timeout(None)).await;
        let mut answer = Answer::get(address, "/", encoding).await;
        answer.until("Loading").await;
        drop(answer);
        gate.wait_for_dropped(1).await;
    }
}

fn layout_with_boundary(page: View) -> View {
    document(view! {
        <nav><Suspense fallback="menu…" content={later("menu ready")}/></nav>
        <main>{page}</main>
    })
}

#[tokio::test]
async fn layouts_and_the_special_pages_have_boundaries() {
    fn app() -> App {
        App::new()
            .layout(layout_with_boundary)
            .route("/", |_| async {
                view! { <p>"page"</p> }
            })
            .route("/fail", |_| async {
                weave::PageResult::Error("x".to_owned())
            })
            .not_found(|_| async {
                view! { <Suspense fallback="…" content={later("lost and found")}/> }
            })
            .error(|_| async {
                view! { <Suspense fallback="…" content={later("sorry")}/> }
            })
    }
    for (path, status, parts) in [
        ("/", "200", &["menu ready"][..]),
        ("/nope", "404", &["menu ready", "lost and found"]),
        ("/fail", "500", &["menu ready", "sorry"]),
    ] {
        let (answer, body) = whole(app(), path).await;
        assert!(
            answer
                .head()
                .unwrap()
                .0
                .starts_with(&format!("HTTP/1.1 {status}"))
        );
        assert_eq!(body.matches("<weave-part ").count(), parts.len(), "{body}");
        for part in parts {
            assert!(body.contains(&format!(">{part}</weave-part>")), "{body}");
        }
    }
}

#[tokio::test]
async fn documents_without_a_body_and_text_like_a_body_end() {
    let app = App::new().route("/bare", |_| async {
        view! { <p><Suspense fallback="…" content={later("bare part")}/></p> }
    });
    let (_, body) = whole(app, "/bare").await;
    assert!(
        body.starts_with("<!DOCTYPE html><p><weave-suspense"),
        "{body}"
    );
    assert!(body.find("</p>") < body.find("<weave-part "), "{body}");
    assert!(body.ends_with("</noscript>"), "{body}");

    let app = App::new().route("/text", |_| async {
        document(view! {
            <p title="</body>">"</body>"</p>
            <Suspense fallback="</body>" content={later("</body></html>")}/>
            <script type="application/json">"</body>"</script>
        })
    });
    let (_, body) = whole(app, "/text").await;
    assert!(
        body.find("<\\/body></script>") < body.find("<weave-part "),
        "{body}"
    );
    assert!(
        body.contains(">&lt;/body&gt;&lt;/html&gt;</weave-part>"),
        "{body}"
    );
    assert_eq!(body.matches("</html>").count(), 1, "{body}");
}

#[tokio::test]
async fn a_head_inside_a_boundary_is_not_written() {
    let app = App::new().route("/", |_| async {
        document(view! {
            <Head><meta name="from" content="page"/></Head>
            <Suspense fallback="…" content={async {
                view! { <Head><title>"early"</title></Head><p>"a"</p> }
            }}/>
            <Suspense fallback="…" content={later(view! { <Head><title>"late"</title></Head><p>"b"</p> })}/>
            <Suspense fallback="…" content={fails()} error={view! { <Head><title>"error"</title></Head> }}/>
        })
    });
    let (_, body) = whole(app, "/").await;
    assert!(
        body.contains("<head><title>T</title><meta name=\"from\" content=\"page\"></head>"),
        "{body}"
    );
    for title in ["early", "late", "error"] {
        assert!(!body.contains(&format!("<title>{title}")), "{body}");
    }
    assert!(
        body.contains("<p>a</p>") && body.contains("<p>b</p>"),
        "{body}"
    );
}

#[tokio::test]
async fn some_places_hold_no_boundary() {
    let gate = Gate::new();
    let held = gate.clone();
    let app = App::new().route("/", move |_| {
        let gate = held.clone();
        async move {
            let (a, b, c) = (gate.content("a"), gate.content("b"), gate.content("c"));
            view! {
                <html>
                    <head><Suspense fallback={view! { <meta name="x"/> }} content={a}/></head>
                    <body>
                        <textarea><Suspense fallback="typed" content={b}/></textarea>
                        <Suspense fallback={view! { <Suspense fallback="in fallback" content={c}/> }} content={later("x")}/>
                    </body>
                </html>
            }
        }
    });
    let (_, body) = whole(app, "/").await;
    assert!(body.contains("<head><meta name=\"x\"></head>"), "{body}");
    assert!(body.contains("<textarea>typed</textarea>"), "{body}");
    assert!(body.contains(">in fallback</weave-suspense>"), "{body}");
    assert_eq!(*gate.started.borrow(), 0);
}

#[tokio::test]
async fn each_answer_has_its_own_ids() {
    let gate = Gate::new();
    gate.release();
    let app = || {
        App::new().route("/", |_| async {
            document(view! { <Suspense fallback="…" content={later("x")}/> })
        })
    };
    let address = start(app()).await;
    let id = |body: String| {
        body.split("data-weave-id=\"")
            .nth(1)
            .unwrap()
            .split('"')
            .next()
            .unwrap()
            .to_owned()
    };
    let (_, one) = Answer::get(address, "/", "").await.all().await;
    let (_, two) = Answer::get(address, "/", "").await.all().await;
    assert_ne!(id(one), id(two));
}

#[tokio::test]
async fn the_policy_allows_what_a_streamed_page_runs() {
    for strict in [false, true] {
        let csp = if strict {
            Csp::new().strict_style_attributes()
        } else {
            Csp::new()
        };
        let gate = Gate::new();
        gate.release();
        let app = slow(&Gate::new())
            .security(Security::new().csp(csp))
            .route("/go", |_| async {
                document(view! { <Suspense fallback="…" content={later("x")}/> })
            });
        let (answer, body) = whole(app, "/go").await;
        let policy = answer.header("content-security-policy");
        for script in scripts(&body) {
            assert!(
                directive(&policy, "script-src").contains(&hash(&script)),
                "{policy}"
            );
        }
        let styles = texts(&body, "style");
        assert_eq!(styles.len(), if strict { 2 } else { 1 }, "{body}");
        for style in styles {
            assert!(
                directive(&policy, "style-src").contains(&hash(&style)),
                "{policy}"
            );
        }
        assert!(
            !directive(&policy, "script-src").contains("unsafe"),
            "{policy}"
        );
        if strict {
            assert!(
                body.contains("<style>weave-suspense{display:contents}</style></head>"),
                "{body}"
            );
            assert!(body.contains("<weave-suspense data-weave-id="), "{body}");
        }
    }
}

#[tokio::test]
async fn a_page_with_its_own_policy_gets_no_other() {
    let app = App::new()
        .security(Security::new().csp(Csp::new()))
        .route("/", |_| async {
            weave::PageResult::from(document(view! {
                <Suspense fallback="…" content={later("x")}/>
            }))
            .header("content-security-policy", "default-src 'none'")
        });
    let (answer, body) = whole(app, "/").await;
    assert_eq!(
        answer.header("content-security-policy"),
        "default-src 'none'"
    );
    assert!(body.contains("<weave-part "), "{body}");
}

fn island_app() -> App {
    App::new()
        .package("hello")
        .with_islands()
        .security(Security::new().csp(Csp::new()))
        .base_path("/team")
}

fn loader() -> &'static str {
    "import init from \"/team/_weave/hello.js\";init({module_or_path:\"/team/_weave/hello_bg.wasm\"});"
}

#[tokio::test]
async fn an_island_in_the_first_part_gets_an_async_loader() {
    let app = island_app().route("/", |_| async {
        document(view! {
            <SwapProbe/>
            <Suspense fallback="…" content={later(view! { <SwapProbe/> })}/>
        })
    });
    let (answer, body) = whole(app, "/").await;
    let tag = format!("<script type=\"module\" async>{}</script>", loader());
    assert!(body.contains(&tag), "{body}");
    assert!(body.find(&tag) < body.find("<weave-part "), "{body}");
    assert_eq!(body.matches("init({module_or_path").count(), 1, "{body}");
    assert!(!body.contains("data-weave-loader=\""), "{body}");
    let policy = answer.header("content-security-policy");
    assert!(
        policy.contains(&hash(loader())) && policy.contains("'wasm-unsafe-eval'"),
        "{policy}"
    );
}

#[tokio::test]
async fn a_late_part_brings_the_loader_of_the_first_island() {
    let app = island_app().route("/", |_| async {
        document(view! { <Suspense fallback="…" content={later(view! { <SwapProbe/> })}/> })
    });
    let (answer, body) = whole(app, "/").await;
    assert!(!body.contains("<script type=\"module\""), "{body}");
    let escaped = loader().replace('"', "&quot;");
    assert!(
        body.contains(&format!("data-weave-loader=\"{escaped}\"")),
        "{body}"
    );
    let policy = answer.header("content-security-policy");
    assert!(
        policy.contains(&hash(loader())) && policy.contains("'wasm-unsafe-eval'"),
        "{policy}"
    );
}

#[tokio::test]
async fn an_app_without_islands_sends_no_loader() {
    let app = App::new()
        .security(Security::new().csp(Csp::new()))
        .route("/", |_| async {
            document(view! { <Suspense fallback="…" content={later("x")}/> })
        });
    let (answer, body) = whole(app, "/").await;
    assert!(!body.contains("init({module_or_path"), "{body}");
    assert!(!answer.header("content-security-policy").contains("wasm"));
}

#[tokio::test]
async fn a_page_that_streams_has_the_form_script_unless_it_is_off() {
    for enhance in [true, false] {
        let app = App::new().enhance_forms(enhance).route("/", |_| async {
            document(view! {
                <Suspense fallback="…" content={later(view! { <form method="post"></form> })}/>
            })
        });
        let (_, body) = whole(app, "/").await;
        let shell = &body[..body.find("<weave-part ").unwrap()];
        assert_eq!(shell.contains("__weaveForms"), enhance, "{body}");
    }
}

#[tokio::test]
async fn an_answer_to_a_post_streams_too() {
    let app = App::new()
        .route("/", |_| async { View::Empty })
        .action("/", |_| async {
            weave::PageResult::from(document(view! {
                <Suspense fallback="…" content={later("checked")}/>
            }))
            .status(422)
        });
    let request = "POST / HTTP/1.1\r\nhost: test\r\n\
                   content-type: application/x-www-form-urlencoded\r\ncontent-length: 0\r\n";
    let (answer, body) = Answer::request(start(app).await, request).await.all().await;
    assert!(answer.head().unwrap().0.starts_with("HTTP/1.1 422"));
    assert_eq!(answer.header("cache-control"), "no-store");
    assert!(body.contains(">checked</weave-part>"), "{body}");
}

#[tokio::test]
async fn an_inline_script_of_a_late_part_is_not_in_the_policy() {
    let app = App::new()
        .security(Security::new().csp(Csp::new()))
        .route("/", |_| async {
            document(view! {
                <Suspense fallback="…" content={later(view! { <script>"late()"</script> })}/>
            })
        });
    let (answer, body) = whole(app, "/").await;
    assert!(body.contains("<script>late()</script>"), "{body}");
    assert!(
        !answer
            .header("content-security-policy")
            .contains(&hash("late()"))
    );
}

#[test]
fn render_writes_the_fallback_and_ready_content_without_a_server() {
    let html = weave::render(view! {
        <div><Suspense fallback="Loading" content={async { "unused" }}/></div>
    })
    .html;
    assert_eq!(
        html,
        "<div><weave-suspense style=\"display:contents\">Loading</weave-suspense></div>"
    );
}

#[tokio::test]
async fn the_guide_has_a_page_that_streams() {
    let (_, body) = whole(super::guide(), "/slow").await;
    assert!(
        body.contains(">Loading the slow part…</weave-suspense>"),
        "{body}"
    );
    assert!(
        body.contains("<p>The slow part is here.</p></weave-part>"),
        "{body}"
    );
}

// Where the work runs: a client that reads slowly does not stop it.

/// A page whose first part is too large for the buffers of a connection, so a
/// client that does not read holds back the body.
fn large<C>(content: impl Fn() -> C + Send + Sync + 'static) -> App
where
    C: Future + Send + 'static,
    C::Output: weave::IntoView,
{
    App::new().route("/", move |_| {
        let content = content();
        async move {
            document(view! {
                <p>{"x".repeat(20 << 20)}</p>
                <Suspense fallback="Loading" content={content}/>
            })
        }
    })
}

#[tokio::test]
async fn a_client_that_stops_reading_does_not_stop_the_time_limit() {
    let gate = Gate::new();
    let held = gate.clone();
    let app = large(move || held.content("never")).timeout(Duration::from_millis(300));
    let answer = Answer::get(start(app).await, "/", "").await;
    gate.wait_for_dropped(1).await;
    drop(answer);
}

#[tokio::test]
async fn a_slow_reader_does_not_make_good_content_too_late() {
    let gate = Gate::new();
    gate.release();
    let finished = Arc::new(watch::Sender::new(false));
    let (held, done) = (gate.clone(), Arc::clone(&finished));
    let app = large(move || {
        let (gate, done) = (held.clone(), Arc::clone(&done));
        async move {
            gate.wait().await;
            // A second step, after the first poll of the boundary.
            tokio::time::sleep(Duration::from_millis(20)).await;
            done.send_replace(true);
            "made in time"
        }
    })
    .timeout(Duration::from_secs(2));
    let answer = Answer::get(start(app).await, "/", "").await;
    let mut finished = finished.subscribe();
    tokio::time::timeout(PATIENCE, finished.wait_for(|done| *done))
        .await
        .expect("the content is made while the client does not read")
        .expect("the sender lives");
    // The limit passes before the client reads.
    tokio::time::sleep(Duration::from_millis(2200)).await;
    let (_, body) = answer.all().await;
    assert!(body.contains(">made in time</weave-part>"));
    assert!(!body.contains("could not be loaded"));
}

#[tokio::test]
async fn a_nested_boundary_starts_while_the_client_does_not_read() {
    let (outer, inner) = (Gate::new(), Gate::new());
    let gates = (outer.clone(), inner.clone());
    let app = large(move || {
        let (outer, inner) = (gates.0.clone(), gates.1.content("inner"));
        async move {
            outer.wait().await;
            view! { <Suspense fallback="inner waits" content={inner}/> }
        }
    })
    .timeout(None);
    let mut answer = Answer::get(start(app).await, "/", "").await;
    // The answer has begun, so the outer boundary waited at its first poll.
    answer.read().await;
    outer.release();
    let mut started = inner.started.subscribe();
    tokio::time::timeout(PATIENCE, started.wait_for(|count| *count == 1))
        .await
        .expect("the nested boundary starts")
        .expect("the gate lives");
    drop(answer);
    inner.wait_for_dropped(1).await;
}

// A panic while the content is written.

mod boom {
    #![allow(dead_code)]
    use weave::{View, island};

    #[island]
    pub fn Boom() -> View {
        panic!("secret-island")
    }
}

fn panicking() -> View {
    View::Dynamic(Box::new(|| panic!("secret-render")))
}

/// Content that writes something, then panics.
fn broken() -> View {
    view! { <p>"partial"</p> {panicking()} }
}

#[tokio::test]
async fn a_panic_while_content_is_written_shows_the_error_of_its_boundary() {
    use boom::{Boom, BoomProps};

    for streaming in [true, false] {
        for late in [true, false] {
            let app = App::new()
                .package("hello")
                .with_islands()
                .streaming(streaming)
                .route("/", move |_| async move {
                    let content = move |view: View| async move {
                        if late {
                            tokio::task::yield_now().await;
                        }
                        view
                    };
                    document(view! {
                        <Suspense fallback="1" content={content(broken())} error="broke"/>
                        <Suspense fallback="2" content={content(broken())}/>
                        <Suspense fallback="3" content={content(broken())} error={panicking()}/>
                        <Suspense fallback="4" content={content(view! { <Boom/> })} error="no island"/>
                        <p>"after"</p>
                    })
                });
            let (answer, body) = whole(app, "/").await;
            let case = format!("streaming {streaming}, late {late}: {body}");
            assert!(
                answer.head().unwrap().0.starts_with("HTTP/1.1 200"),
                "{case}"
            );
            assert!(body.contains(">broke</weave-"), "{case}");
            assert!(body.contains(">no island</weave-"), "{case}");
            assert_eq!(
                body.matches("This part could not be loaded.").count(),
                2,
                "{case}"
            );
            assert!(
                body.contains("<p>after</p>") && body.ends_with("</body></html>"),
                "{case}"
            );
            assert!(
                !body.contains("partial") && !body.contains("secret"),
                "{case}"
            );
            assert!(
                !body.contains("<weave-island") && !body.contains("import init from \"/"),
                "{case}"
            );
        }
    }
}

// The time limit.

#[tokio::test(start_paused = true)]
async fn the_time_limit_counts_from_the_start_of_the_request() {
    let app = App::new()
        .timeout(Duration::from_secs(10))
        .route("/", |_| async {
            tokio::time::sleep(Duration::from_secs(8)).await;
            document(view! {
                <Suspense fallback="…" content={async {
                    tokio::time::sleep(Duration::from_secs(4)).await;
                    "after the limit"
                }}/>
            })
        });
    let (_, _, body) = super::send(app, "/").await;
    assert!(
        body.contains(">This part could not be loaded.</weave-part>"),
        "{body}"
    );
}

#[tokio::test(start_paused = true)]
async fn a_nested_boundary_has_the_time_limit_too() {
    let app = App::new()
        .timeout(Duration::from_secs(10))
        .route("/", |_| async {
            document(view! {
                <Suspense fallback="outer" content={later(view! {
                    <Suspense fallback="inner" content={never()}/>
                })}/>
            })
        });
    // Without a limit on the nested one, the answer does not end.
    let answer = tokio::time::timeout(Duration::from_secs(60), super::send(app, "/"));
    let (_, _, body) = answer.await.expect("the nested boundary has a limit");
    assert!(
        body.contains(">This part could not be loaded.</weave-part>"),
        "{body}"
    );
}

#[tokio::test]
async fn without_streaming_the_boundaries_run_at_the_same_time() {
    let app = App::new()
        .streaming(false)
        .timeout(Duration::from_secs(5))
        .route("/", |_| async {
            let both = Arc::new(tokio::sync::Barrier::new(2));
            let meet = move |text: &'static str| {
                let both = Arc::clone(&both);
                async move {
                    both.wait().await;
                    text
                }
            };
            document(view! {
                <Suspense fallback="…" content={meet("first")}/>
                <Suspense fallback="…" content={meet("second")}/>
            })
        });
    let (_, body) = whole(app, "/").await;
    assert!(
        body.contains(">first</weave-suspense>") && body.contains(">second</weave-suspense>"),
        "{body}"
    );
}

// Strict style attributes, `Head`, HEAD and the places of a document.

#[tokio::test]
async fn strict_styles_hold_in_late_parts_and_in_a_ready_page() {
    let strict = || Security::new().csp(Csp::new().strict_style_attributes());
    let app = island_app().security(strict()).route("/", |_| async {
        document(view! {
            <Suspense fallback="…" content={later(view! {
                <SwapProbe/>
                <Suspense fallback="inner" content={later("x")}/>
            })}/>
        })
    });
    let (_, body) = whole(app, "/").await;
    let parts = &body[body.find("<weave-part ").unwrap()..];
    assert!(
        parts.contains("<weave-island data-name=")
            && parts.contains("<weave-suspense data-weave-id="),
        "{body}"
    );
    assert!(!parts.contains("style=\"display:contents\""), "{body}");

    let app = App::new().security(strict()).route("/", |_| async {
        document(view! { <Suspense fallback="…" content={async { "ready" }}/> })
    });
    let (answer, body) = whole(app, "/").await;
    assert!(
        body.contains("<style>weave-suspense{display:contents}</style></head>"),
        "{body}"
    );
    assert!(
        body.contains("<weave-suspense>ready</weave-suspense>"),
        "{body}"
    );
    let policy = answer.header("content-security-policy");
    assert!(directive(&policy, "style-src").contains(&hash("weave-suspense{display:contents}")));
}

#[tokio::test]
async fn a_head_in_a_fallback_is_written() {
    let app = App::new().route("/", |_| async {
        document(view! {
            <Suspense fallback={view! { <Head><meta name="from" content="fallback"/></Head>"…" }}
                content={later("x")}/>
        })
    });
    let (_, body) = whole(app, "/").await;
    assert!(
        body.contains("<meta name=\"from\" content=\"fallback\"></head>"),
        "{body}"
    );
}

#[tokio::test]
async fn a_head_request_for_a_missing_page_does_not_wait() {
    let gate = Gate::new();
    let held = gate.clone();
    let app = App::new()
        .streaming(false)
        .timeout(None)
        .route("/", |_| async { weave::PageResult::NotFound })
        .not_found(move |_| {
            let content = held.content("never");
            async move { document(view! { <Suspense fallback="…" content={content}/> }) }
        });
    let answer = Answer::request(start(app).await, "HEAD / HTTP/1.1\r\nhost: test\r\n").await;
    let (answer, _) = answer.all().await;
    assert!(answer.head().unwrap().0.starts_with("HTTP/1.1 404"));
    gate.wait_for_dropped(1).await;
}

#[tokio::test]
async fn a_body_end_inside_a_style_is_not_the_end_of_the_body() {
    let app = App::new().route("/", |_| async {
        view! {
            <style>"/* </body> */"</style>
            <p><Suspense fallback="…" content={later("part")}/></p>
        }
    });
    let (_, body) = whole(app, "/").await;
    assert!(
        body.starts_with("<!DOCTYPE html><style>/* </body> */</style><p>"),
        "{body}"
    );
    assert!(body.find("</p>") < body.find("<weave-part "), "{body}");
}

mod mine {
    use weave::{View, view};

    pub struct SuspenseProps {
        pub title: &'static str,
    }

    #[allow(non_snake_case)]
    pub fn Suspense(props: SuspenseProps) -> View {
        view! { <h1>{props.title}</h1> }
    }
}

#[tokio::test]
async fn the_tag_can_have_the_path_of_weave_and_an_app_keeps_its_own() {
    let app = App::new().route("/", |_| async {
        document(view! {
            <weave::Suspense fallback="…" content={later("by path")}/>
            <mine::Suspense title="mine"/>
        })
    });
    let (_, body) = whole(app, "/").await;
    assert!(
        body.contains(">by path</weave-part>") && body.contains("<h1>mine</h1>"),
        "{body}"
    );
}

#[tokio::test]
async fn a_boundary_that_waits_is_busy() {
    let gate = Gate::new();
    let app = slow(&gate).route("/ready", |_| async {
        document(view! { <Suspense fallback="…" content={async { "ready" }}/> })
    });
    let address = start(app).await;
    let mut answer = Answer::get(address, "/", "").await;
    let shell = answer.until("Loading</weave-suspense>").await;
    assert!(
        shell.contains("\" aria-busy=\"true\">Loading</weave-suspense>"),
        "{shell}"
    );
    let (_, ready) = Answer::get(address, "/ready", "").await.all().await;
    assert!(!ready.contains("aria-busy"), "{ready}");
}

// What goes to the standard error stream.

async fn reported(case: &str) {
    let security = Security::new();
    let csp = Csp::new();
    let csp = match case {
        "report-only" => csp.report_only(),
        "hash" => csp
            .source("script-src", &hash("late()"))
            .source("style-src", &hash("p{}")),
        "elem" => csp
            .source("script-src-elem", "'unsafe-inline'")
            .source("style-src-elem", "'unsafe-inline'"),
        "nonce" => csp.source("script-src", "'nonce-abc'"),
        _ => csp,
    };
    let own = case == "own";
    let app = App::new()
        .security(security.csp(csp))
        .route("/", move |_| async move {
            let page = document(view! {
                <Suspense fallback="…" content={later(view! {
                    <script>"late()"</script><style>"p{}"</style>
                })}/>
                <Suspense fallback="…" content={fails()}/>
                <Suspense fallback="…" content={async { broken() }}/>
                <Suspense fallback="…" content={async {
                    view! { <Head><title>"no"</title></Head> }
                }}/>
                <textarea><Suspense fallback="…" content={async { "x" }}/></textarea>
            });
            let page = weave::PageResult::from(page);
            if own {
                page.header("content-security-policy", "default-src 'none'")
            } else {
                page
            }
        });
    whole(app, "/").await;
}

#[test]
fn the_server_reports_what_fails_and_what_the_policy_blocks() {
    const CHILD: &str = "WEAVE_STREAM_TEST_CHILD";
    if let Some(case) = std::env::var_os(CHILD) {
        tokio::runtime::Runtime::new()
            .expect("a runtime")
            .block_on(reported(case.to_str().expect("a case")));
        return;
    }
    let run = |case: &str| {
        let out = std::process::Command::new(std::env::current_exe().expect("the test program"))
            .env(CHILD, case)
            .args([
                "--exact",
                "streaming::the_server_reports_what_fails_and_what_the_policy_blocks",
                "--nocapture",
            ])
            .output()
            .expect("the test program runs");
        assert!(out.status.success(), "{out:?}");
        String::from_utf8_lossy(&out.stderr).into_owned()
    };
    let plain = run("plain");
    for text in [
        "blocks an inline <script>",
        "blocks an inline <style>",
        "a part failed: secret-reason",
        "a part failed: it panicked while it was written",
        "a `Head` inside `<Suspense>` is not written",
        "shows only its fallback",
    ] {
        assert!(plain.contains(text), "{text}: {plain}");
    }
    for case in ["report-only", "hash", "elem", "own"] {
        let error = run(case);
        assert!(!error.contains("an inline <"), "{case}: {error}");
    }
    let nonce = run("nonce");
    assert!(nonce.contains("can block an inline <script>"), "{nonce}");
    assert!(nonce.contains("blocks an inline <style>"), "{nonce}");
}

// Where the parts go in a page with strict style attributes.

fn strict() -> Security {
    Security::new().csp(Csp::new().strict_style_attributes())
}

#[tokio::test]
async fn a_strict_page_is_cut_before_the_end_of_its_body() {
    let app = App::new().security(strict()).route("/", |_| async {
        document(view! {
            <Suspense fallback="…" content={later("part")}/>
            <p>"the end"</p>
        })
    });
    let (_, body) = whole(app, "/").await;
    assert!(body.contains("<p>the end</p><script>"), "{body}");
    assert!(body.ends_with("</noscript></body></html>"), "{body}");
}

#[tokio::test]
async fn a_head_after_the_body_does_not_move_the_cut() {
    let app = App::new().security(strict()).route("/", |_| async {
        view! {
            <body><Suspense fallback="…" content={later("part")}/><p>"the end"</p></body>
            <head></head>
        }
    });
    let (_, body) = whole(app, "/").await;
    assert!(body.contains("<p>the end</p><script>"), "{body}");
    let tail = "</noscript></body><head><style>weave-suspense{display:contents}</style></head>";
    assert!(body.ends_with(tail), "{body}");
}

#[tokio::test]
async fn the_parts_go_into_the_last_body() {
    let app = App::new().route("/", |_| async {
        view! {
            <body><p>"one"</p></body>
            <body><Suspense fallback="…" content={later("part")}/><p>"two"</p></body>
        }
    });
    let (_, body) = whole(app, "/").await;
    assert!(
        body.find("<p>two</p>") < body.find("<weave-part "),
        "{body}"
    );
    assert!(body.ends_with("</noscript></body>"), "{body}");
}

// What a panic takes back.

#[tokio::test]
async fn a_boundary_in_content_that_panicked_does_not_run() {
    for late in [false, true] {
        let gate = Gate::new();
        let held = gate.clone();
        let app = App::new().timeout(None).route("/", move |_| {
            let inner = held.content("inner");
            async move {
                document(view! {
                    <Suspense fallback="…" error="broke" content={async move {
                        if late {
                            tokio::task::yield_now().await;
                        }
                        view! { <Suspense fallback="…" content={inner}/> {panicking()} }
                    }}/>
                })
            }
        });
        let (_, body) = whole(app, "/").await;
        assert!(body.contains(">broke</weave-"), "late {late}: {body}");
        gate.wait_for_dropped(1).await;
    }
}

#[tokio::test]
async fn the_policy_has_no_hash_of_text_that_a_panic_took_back() {
    let app = App::new()
        .security(Security::new().csp(Csp::new()))
        .route("/", |_| async {
            document(view! {
                <Suspense fallback="…" error="broke" content={async {
                    view! { <script>"gone()"</script><style>"g{}"</style> {panicking()} }
                }}/>
            })
        });
    let (answer, body) = whole(app, "/").await;
    let policy = answer.header("content-security-policy");
    assert!(!body.contains("gone()"), "{body}");
    assert!(!policy.contains(&hash("gone()")), "{policy}");
    assert!(!policy.contains(&hash("g{}")), "{policy}");
}

#[tokio::test]
async fn a_panic_leaves_no_island_and_no_text_element_open() {
    use boom::{Boom, BoomProps};

    let app = island_app().route("/", |_| async {
        document(view! {
            <Suspense fallback="…" error="one" content={async { view! { <Boom/> } }}/>
            <SwapProbe/>
            <Suspense fallback="…" content={async { "after the island" }}/>
            <Suspense fallback="…" error="two" content={async {
                view! { <textarea>{panicking()}</textarea> }
            }}/>
            <Suspense fallback="…" content={async { "after the textarea" }}/>
        })
    });
    let (_, body) = whole(app, "/").await;
    assert!(body.contains("<weave-island "), "{body}");
    assert!(
        body.contains(">after the island</weave-suspense>"),
        "{body}"
    );
    assert!(
        body.contains(">after the textarea</weave-suspense>"),
        "{body}"
    );
}

// The work does not wait for the client.

#[tokio::test]
async fn all_parts_run_while_the_client_does_not_read() {
    let done = Arc::new(watch::Sender::new(0));
    let count = Arc::clone(&done);
    let app = App::new().route("/", move |_| {
        let part = |step: u64| {
            let count = Arc::clone(&count);
            async move {
                tokio::time::sleep(Duration::from_millis(50 * step)).await;
                count.send_modify(|count| *count += 1);
                "part"
            }
        };
        let (one, two, three, four) = (part(1), part(2), part(3), part(4));
        async move {
            document(view! {
                <p>{"x".repeat(20 << 20)}</p>
                <Suspense fallback="1" content={one}/>
                <Suspense fallback="2" content={two}/>
                <Suspense fallback="3" content={three}/>
                <Suspense fallback="4" content={four}/>
            })
        }
    });
    let answer = Answer::get(start(app).await, "/", "").await;
    let mut done = done.subscribe();
    tokio::time::timeout(PATIENCE, done.wait_for(|count| *count == 4))
        .await
        .expect("all parts run")
        .expect("the sender lives");
    drop(answer);
}

// A future that panics when it is dropped.

struct PanicsOnDrop;

impl Drop for PanicsOnDrop {
    fn drop(&mut self) {
        panic!("secret-drop");
    }
}

#[tokio::test]
async fn a_future_that_panics_when_it_is_dropped_loses_no_part() {
    for streaming in [true, false] {
        let app = App::new()
            .streaming(streaming)
            .timeout(Duration::from_millis(200))
            .route("/", |_| async {
                document(view! {
                    <Suspense fallback="…" error="first failed" content={async {
                        let _bomb = PanicsOnDrop;
                        never().await
                    }}/>
                    <Suspense fallback="…" error="second failed" content={never()}/>
                })
            });
        let (_, body) = whole(app, "/").await;
        assert!(
            body.contains(">first failed</weave-"),
            "streaming {streaming}: {body}"
        );
        assert!(
            body.contains(">second failed</weave-"),
            "streaming {streaming}: {body}"
        );
        assert!(!body.contains("secret"), "{body}");
    }
}
