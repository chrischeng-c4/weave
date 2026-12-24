//! The helpers do what they say. A test of an app can trust a result such as
//! "no violation" only when the helper reports a violation that is there.

use std::time::{Duration, Instant};

use axum::Router;
use axum::http::header;
use axum::response::{Html, Redirect};
use axum::routing::get;
use weave_browser_test::{Page, PostRule, TestServer};

const FORM: &str = r#"<!doctype html>
<form method="post" action="/"><input name="item"><button name="way" value="add">Add</button></form>
<button id="fetch">Fetch</button><p id="out">none</p>
<script>
  console.log("ready", 1);
  document.getElementById("out").textContent = "script ran";
  document.getElementById("fetch").onclick = async () => {
    const out = document.getElementById("out");
    try {
      const answer = await fetch("/", { method: "POST", body: "a=1", headers: { "x-test": "yes" } });
      out.textContent = answer.status + " " + await answer.text();
    } catch (error) {
      out.textContent = "no connection";
    }
  };
</script>"#;

const OUT: &str = "document.getElementById('out').textContent";

async fn form() -> (TestServer, Page) {
    let router = Router::new().route("/", get(async || Html(FORM)).post(async || Html("posted")));
    let server = TestServer::start(router).await;
    let page = Page::open().await;
    page.goto(&server.url("/")).await;
    (server, page)
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn click_uses_the_settled_position_after_reflow() {
    let (_server, page) = form().await;
    page.eval(
        r#"(() => {
            const button = document.getElementById('fetch');
            button.addEventListener('click', event => {
                if (event.isTrusted) window.hits = (window.hits || 0) + 1;
            });
            const scroll = button.scrollIntoView.bind(button);
            button.scrollIntoView = options => {
                scroll(options);
                requestAnimationFrame(() => button.style.transform = 'translateX(150px)');
            };
        })()"#,
    )
    .await;
    page.click("#fetch").await;
    page.expect(
        "one trusted click after the layout settled",
        "window.hits === 1",
    )
    .await;
    page.wait_for_posts(1).await;
    assert_eq!(page.posts().len(), 1);
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_held_post_waits_for_the_release() {
    let (_server, page) = form().await;
    page.on_post(PostRule::Hold);
    page.click("#fetch").await;
    page.click("#fetch").await;
    page.wait_for_posts(2).await;
    page.expect("no answer yet", &format!("{OUT} === 'script ran'"))
        .await;

    page.release_posts();
    page.wait_for("the answer", &format!("{OUT} === '200 posted'"))
        .await;

    let posts = page.posts();
    page.ensure(posts.len() == 2, "two posts").await;
    page.ensure(
        matches!(&*posts[0].kind, "XHR" | "Fetch"),
        "a post of a script",
    )
    .await;
    page.ensure(posts[0].body.as_deref() == Some("a=1"), "the body")
        .await;
    page.ensure(posts[0].header("X-Test") == Some("yes"), "the header")
        .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_post_can_fail_or_get_another_answer() {
    let (_server, page) = form().await;
    page.on_post(PostRule::Fail);
    page.click("#fetch").await;
    page.wait_for("the failure", &format!("{OUT} === 'no connection'"))
        .await;

    page.on_post(PostRule::Answer {
        status: 503,
        body: "busy".to_owned(),
    });
    page.click("#fetch").await;
    page.wait_for("the other answer", &format!("{OUT} === '503 busy'"))
        .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_form_post_has_the_typed_text_and_the_button() {
    let (_server, page) = form().await;
    page.type_into("input", "old").await;
    page.type_into("input", "new text").await;
    page.mark_window().await;
    page.ensure(page.window_is_marked().await, "the mark").await;
    page.click("button[name=way]").await;
    page.wait_for("the answer", "document.body.textContent === 'posted'")
        .await;

    page.ensure(!page.window_is_marked().await, "a full page load")
        .await;
    page.ensure(
        page.posts()[0].body.as_deref() == Some("item=new+text&way=add"),
        "the fields of the form",
    )
    .await;
    page.ensure(
        page.posts()[0].kind == "Document",
        "a post that loads a page",
    )
    .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_console_and_the_scripts_are_seen() {
    let (_server, page) = form().await;
    page.expect("the script", &format!("{OUT} === 'script ran'"))
        .await;
    page.ensure(
        page.console().contains(&"log: ready 1".to_owned()),
        "the message of the script",
    )
    .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn javascript_can_be_turned_off() {
    let (server, page) = form().await;
    page.disable_javascript().await;
    page.goto(&server.url("/")).await;
    page.expect("no script", &format!("{OUT} === 'none'")).await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_violation_of_the_policy_is_reported() {
    let router = Router::new().route(
        "/",
        get(async || {
            (
                [(header::CONTENT_SECURITY_POLICY, "default-src 'none'")],
                Html(
                    "<!doctype html><style>p { color: red }</style>\
                     <script>document.title = 'ran'</script>",
                ),
            )
        }),
    );
    let server = TestServer::start(router).await;
    // With scripts off, the style is still blocked.
    for (javascript, directive) in [(true, "script-src"), (false, "style-src")] {
        let page = Page::open().await;
        if !javascript {
            page.disable_javascript().await;
        }
        page.goto(&server.url("/")).await;
        page.wait_for_violation().await;

        let violations = page.violations();
        page.ensure(
            violations.iter().any(|v| v.starts_with(directive)),
            directive,
        )
        .await;
    }
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
#[should_panic(expected = "script ran")]
async fn a_failed_wait_shows_the_page() {
    let (_server, mut page) = form().await;
    page.timeout = Duration::from_millis(100);
    page.wait_for("something that never happens", "false").await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn the_description_says_which_requests_are_done() {
    let router = Router::new()
        .route("/", get(async || Html(FORM)).post(async || Html("posted")))
        .route("/never", get(async || std::future::pending::<()>().await))
        .route("/moved", get(async || Redirect::to("/later")))
        .route("/later", get(async || std::future::pending::<()>().await));
    let server = TestServer::start(router).await;
    let page = Page::open().await;
    page.goto(&server.url("/")).await;
    page.on_post(PostRule::Fail);
    page.click("#fetch").await;
    page.eval("void fetch('/never'); void fetch('/moved')")
        .await;

    let wanted = [
        format!("GET {} (done)", server.url("/")),
        format!("GET {} (not finished)", server.url("/never")),
        format!("GET {} (redirected)", server.url("/moved")),
        format!("GET {} (not finished)", server.url("/later")),
        format!("POST {} (failed)", server.url("/")),
    ];
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        let description = page.describe().await;
        if wanted.iter().all(|line| description.contains(line)) {
            break;
        }
        assert!(Instant::now() < end, "{description}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// A browser test sees an `init()` of an island package that fails.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn a_rejection_that_nothing_handles_is_in_the_console() {
    let (_server, page) = form().await;
    page.eval("void Promise.reject(new Error('lost promise'))")
        .await;
    let end = Instant::now() + Duration::from_secs(10);
    while !page
        .console()
        .iter()
        .any(|line| line.contains("lost promise"))
    {
        assert!(Instant::now() < end, "{}", page.describe().await);
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

// What the docs of `Csp::strict_style_attributes` say about scripts that
// change a style.
#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn style_src_attr_blocks_set_attribute_and_not_the_cssom() {
    let router = Router::new().route(
        "/",
        get(async || {
            (
                [(header::CONTENT_SECURITY_POLICY, "style-src-attr 'none'")],
                Html("<!doctype html><p>text</p>"),
            )
        }),
    );
    let server = TestServer::start(router).await;
    let page = Page::open().await;
    page.goto(&server.url("/")).await;

    page.eval("document.querySelector('p').style.display = 'none'")
        .await;
    page.expect(
        "the CSSOM works",
        "getComputedStyle(document.querySelector('p')).display === 'none'",
    )
    .await;
    page.ensure(page.violations().is_empty(), "no violation of the CSSOM")
        .await;

    page.eval("document.querySelector('p').setAttribute('style', 'display:inline')")
        .await;
    page.wait_for_violation().await;
    page.expect(
        "the attribute has no effect",
        "getComputedStyle(document.querySelector('p')).display !== 'inline'",
    )
    .await;
}
