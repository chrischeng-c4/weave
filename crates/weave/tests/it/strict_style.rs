//! `Csp::strict_style_attributes`: islands keep their layout without a
//! `style` attribute.

use hello::islands::counter::{Counter, CounterProps};
use weave::{App, Csp, PageRequest, PageResult, Security, View, view};

use super::{directive, send, source_of, value};

const RULE: &str = "weave-island{display:contents}";
const LOADER: &str =
    "import init from \"/_weave/hello.js\";init({module_or_path:\"/_weave/hello_bg.wasm\"});";

fn island_page() -> View {
    view! { <html><head></head><body><Counter initial=0/></body></html> }
}

fn islands() -> App {
    App::new()
        .package("hello")
        .with_islands()
        .route("/", |_: PageRequest| async { island_page() })
}

// The default must stay byte for byte: the HTML and the header.
#[tokio::test]
async fn without_the_setting_the_html_and_the_policy_do_not_change() {
    let app = islands().security(Security::new().csp(Csp::new()));
    let (_, headers, body) = send(app, "/").await;
    let island = "<weave-island style=\"display:contents\" data-name=\"Counter\"";
    assert!(body.starts_with(&format!("<!DOCTYPE html><html><head></head><body>{island}")));
    assert!(body.ends_with(&format!(
        "</weave-island><script type=\"module\">{LOADER}</script></body></html>"
    )));
    assert!(!body.contains("<style"), "{body}");
    assert_eq!(
        value(&headers, "content-security-policy"),
        format!(
            "default-src 'self'; script-src 'self' {} 'wasm-unsafe-eval'; style-src 'self'; \
             style-src-attr 'unsafe-inline'; img-src 'self' data:; object-src 'none'; \
             base-uri 'self'; form-action 'self'; frame-ancestors 'self'",
            source_of(LOADER)
        )
    );
}

fn strict(app: App) -> App {
    app.security(Security::new().csp(Csp::new().strict_style_attributes()))
}

fn rule_tag() -> String {
    format!("<style>{RULE}</style>")
}

/// The page has the rule one time, no `style` attribute, and the policy allows
/// exactly that rule.
fn assert_strict(policy: &str, body: &str) {
    assert!(!body.contains(" style="), "{body}");
    assert_eq!(body.matches(&rule_tag()).count(), 1, "{body}");
    assert_eq!(directive(policy, "style-src-attr"), ["'none'"], "{policy}");
    assert!(
        directive(policy, "style-src").contains(&source_of(RULE).as_str()),
        "{policy}"
    );
    assert!(!policy.contains("unsafe-inline"), "{policy}");
    assert!(!policy.contains("'unsafe-eval'"), "{policy}");
}

fn policy(headers: &axum::http::HeaderMap) -> String {
    value(headers, "content-security-policy").to_owned()
}

#[test]
fn the_documented_hash_is_the_hash_of_the_rule() {
    assert_eq!(
        source_of(RULE),
        "'sha256-HRUlEah+WO24tCq6flniPOhslQ9xIYMWX2jPA0ZVOtI='"
    );
}

#[tokio::test]
async fn an_island_page_gets_the_rule_at_the_end_of_the_head() {
    let (_, headers, body) = send(strict(islands()), "/").await;
    assert_strict(&policy(&headers), &body);
    assert!(
        body.contains(&format!(
            "<head>{}</head><body><weave-island data-name=\"Counter\"",
            rule_tag()
        )),
        "{body}"
    );
    assert!(directive(&policy(&headers), "script-src").contains(&"'wasm-unsafe-eval'"));
}

#[tokio::test]
async fn a_page_without_islands_gets_nothing_extra() {
    let app = islands().route("/plain", |_: PageRequest| async {
        view! { <html><head></head><body><p>"text"</p></body></html> }
    });
    let (_, headers, body) = send(strict(app), "/plain").await;
    assert_eq!(
        body,
        "<!DOCTYPE html><html><head></head><body><p>text</p></body></html>"
    );
    let policy = policy(&headers);
    assert_eq!(directive(&policy, "style-src"), ["'self'"]);
    assert_eq!(directive(&policy, "script-src"), ["'self'"]);
    assert_eq!(directive(&policy, "style-src-attr"), ["'none'"]);
}

#[tokio::test]
async fn a_form_that_can_bring_an_island_gets_the_rule() {
    fn form() -> View {
        view! { <html><head></head><body><main><form method="post"><button>"Go"</button></form></main></body></html> }
    }
    let app = || {
        islands()
            .route("/form", |_: PageRequest| async { form() })
            .action("/form", |_: PageRequest| async {
                PageResult::from(form()).status(422)
            })
    };
    let (_, headers, body) = send(strict(app()), "/form").await;
    assert!(!body.contains("<weave-island"), "{body}");
    assert_strict(&policy(&headers), &body);
    assert!(directive(&policy(&headers), "script-src").contains(&source_of(LOADER).as_str()));

    // Without the enhancement, or in an app without islands, no rule.
    let (_, _, body) = send(strict(app().enhance_forms(false)), "/form").await;
    assert!(!body.contains("<style"), "{body}");
    let no_islands = App::new().route("/form", |_: PageRequest| async { form() });
    let (_, _, body) = send(strict(no_islands), "/form").await;
    assert!(!body.contains("<style"), "{body}");

    // The answer to a post is a page too.
    let request = axum::http::Request::post("/form")
        .header("content-type", "application/x-www-form-urlencoded")
        .body(axum::body::Body::empty())
        .unwrap();
    let response = tower::ServiceExt::oneshot(strict(app()).into_router(), request)
        .await
        .unwrap();
    assert_eq!(response.status(), 422);
    let policy = policy(response.headers());
    let bytes = http_body_util::BodyExt::collect(response.into_body())
        .await
        .unwrap()
        .to_bytes();
    assert_strict(&policy, std::str::from_utf8(&bytes).unwrap());
}

#[tokio::test]
async fn a_document_without_a_head_gets_the_rule_after_the_doctype() {
    let app = || {
        islands()
            .route("/bare", |_: PageRequest| async {
                view! { <main><Counter initial=0/></main> }
            })
            .route("/body", |_: PageRequest| async {
                view! { <html lang="en"><body><Counter initial=0/></body></html> }
            })
    };
    for (path, next) in [("/bare", "<main>"), ("/body", "<html lang=\"en\">")] {
        let (_, headers, body) = send(strict(app()), path).await;
        assert_strict(&policy(&headers), &body);
        assert!(
            body.starts_with(&format!("<!DOCTYPE html>{}{next}", rule_tag())),
            "{body}"
        );
    }
}

#[tokio::test]
async fn the_404_and_the_error_pages_follow_the_setting() {
    let app = || {
        islands()
            .route("/fail", |_: PageRequest| async {
                PageResult::Error("broken".to_owned())
            })
            .not_found(|_: PageRequest| async { island_page() })
            .error(|_: PageRequest| async { island_page() })
    };
    for (path, status) in [("/nothing", 404), ("/fail", 500)] {
        let (got, headers, body) = send(strict(app()), path).await;
        assert_eq!(got, status);
        assert_strict(&policy(&headers), &body);
    }

    // The built-in pages have no island and no rule.
    let (_, headers, body) = send(strict(islands()), "/nothing").await;
    assert!(!body.contains("<style"), "{body}");
    assert_eq!(directive(&policy(&headers), "style-src"), ["'self'"]);
}

#[tokio::test]
async fn the_rule_works_under_a_base_path() {
    let (_, headers, body) = send(strict(islands().base_path("/team")), "/").await;
    assert_strict(&policy(&headers), &body);
    assert!(body.contains("content=\"/team\""), "{body}");
    assert!(body.contains("/team/_weave/hello.js"), "{body}");
}

#[tokio::test]
async fn report_only_reports_the_strict_policy() {
    let csp = Csp::new().strict_style_attributes().report_only();
    let (_, headers, body) = send(islands().security(Security::new().csp(csp)), "/").await;
    assert_eq!(value(&headers, "content-security-policy"), "");
    assert_strict(
        value(&headers, "content-security-policy-report-only"),
        &body,
    );
}

#[tokio::test]
async fn a_page_with_its_own_policy_keeps_the_rule() {
    let app = islands().route("/own", |_: PageRequest| async {
        PageResult::from(island_page()).header("content-security-policy", "default-src 'self'")
    });
    let (_, headers, body) = send(strict(app), "/own").await;
    assert_eq!(policy(&headers), "default-src 'self'");
    assert_eq!(headers.get_all("content-security-policy").iter().count(), 1);
    assert!(!body.contains(" style="), "{body}");
    assert!(body.contains(&rule_tag()), "{body}");
}

#[tokio::test]
async fn a_source_of_the_app_replaces_none() {
    let csp = Csp::new()
        .source("style-src-attr", "'unsafe-inline'")
        .strict_style_attributes();
    let (_, headers, body) = send(islands().security(Security::new().csp(csp)), "/").await;
    assert_eq!(
        directive(&policy(&headers), "style-src-attr"),
        ["'unsafe-inline'"]
    );
    assert!(!body.contains(" style="), "{body}");
    assert!(body.contains(&rule_tag()), "{body}");
}
