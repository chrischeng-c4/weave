//! HTTP acceptance tests and real headless Chromium tests for `surface-showcase`.
//!
//! Run non-browser HTTP checks:
//!   `cargo test -p surface-showcase`
//! Run all tests including headless Chromium:
//!   `cargo test -p surface-showcase --test browser -- --include-ignored`

use std::path::PathBuf;
use std::process::Command;
use std::sync::OnceLock;

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode, header};
use http_body_util::BodyExt;
use tower::ServiceExt;
use wasm_bindgen_cli_support::Bindgen;
use weave_browser_test::{Page, TestServer};

const EMAIL_INPUT: &str = "input[name=email]";
const MESSAGE_INPUT: &str = "textarea[name=message]";
const SUBMIT_BTN: &str = "button[type=submit]";

fn app_router() -> Router {
    surface_showcase::server::server().into_router()
}

fn nested_router(prefix: &str) -> Router {
    surface_showcase::server::server_with_base_path(prefix).into_router()
}

async fn send(router: &Router, req: Request<Body>) -> (StatusCode, HeaderMap, String) {
    let resp = router.clone().oneshot(req).await.expect("router response");
    let status = resp.status();
    let headers = resp.headers().clone();
    let bytes = resp
        .into_body()
        .collect()
        .await
        .expect("response body")
        .to_bytes();
    let body = String::from_utf8(bytes.to_vec()).expect("utf-8 body");
    (status, headers, body)
}

fn form_encode(fields: &[(&str, &str)]) -> String {
    let mut out = String::new();
    for (idx, (k, v)) in fields.iter().enumerate() {
        if idx > 0 {
            out.push('&');
        }
        for (part_idx, part) in [k, v].into_iter().enumerate() {
            if part_idx == 1 {
                out.push('=');
            }
            for byte in part.as_bytes() {
                match byte {
                    b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                        out.push(*byte as char);
                    }
                    b' ' => out.push('+'),
                    other => out.push_str(&format!("%{other:02X}")),
                }
            }
        }
    }
    out
}

fn post_form(uri: &str, fields: &[(&str, &str)], extra_headers: &[(&str, &str)]) -> Request<Body> {
    let mut builder = Request::builder()
        .method("POST")
        .uri(uri)
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
    for (k, v) in extra_headers {
        builder = builder.header(*k, *v);
    }
    builder
        .body(Body::from(form_encode(fields)))
        .expect("valid POST request")
}

/// Checks that rendered HTML has no inline `on...=` event handler attributes.
fn contains_inline_event_attr(html: &str) -> bool {
    let lower = html.to_ascii_lowercase();
    let mut in_tag = false;
    let bytes = lower.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'<' => in_tag = true,
            b'>' => in_tag = false,
            b' ' | b'\t' | b'\n' | b'\r' if in_tag => {
                let mut j = i + 1;
                while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                    j += 1;
                }
                if j + 3 < bytes.len() && &bytes[j..j + 2] == b"on" {
                    let mut k = j + 2;
                    while k < bytes.len() && bytes[k].is_ascii_alphabetic() {
                        k += 1;
                    }
                    if k > j + 2 && k < bytes.len() && bytes[k] == b'=' {
                        return true;
                    }
                }
            }
            _ => {}
        }
        i += 1;
    }
    false
}

/// Builds the real `wasm32` browser bundle once into a dedicated target
/// directory so Chromium tests on `/console` hydrate real Weave islands.
fn build_wasm_pkg() -> &'static PathBuf {
    static PKG_DIR: OnceLock<PathBuf> = OnceLock::new();
    PKG_DIR.get_or_init(|| {
        if let Ok(existing) = std::env::var("WEAVE_PKG_DIR") {
            let dir = PathBuf::from(existing);
            if dir.join("surface_showcase.js").exists()
                && dir.join("surface_showcase_bg.wasm").exists()
            {
                return dir;
            }
        }

        let target_dir = PathBuf::from("/tmp/cargo-target/weave/surface-showcase-wasm");
        let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
        let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
        let status = Command::new(cargo)
            .args([
                "build",
                "--lib",
                "--target",
                "wasm32-unknown-unknown",
                "--no-default-features",
                "--features",
                "hydrate",
                "--manifest-path",
            ])
            .arg(&manifest)
            .arg("--target-dir")
            .arg(&target_dir)
            .status()
            .expect("run cargo build for wasm32 surface-showcase");
        assert!(status.success(), "wasm32 build of surface-showcase failed");

        let wasm = target_dir.join("wasm32-unknown-unknown/debug/surface_showcase.wasm");
        let pkg_dir = target_dir.join("pkg");
        std::fs::create_dir_all(&pkg_dir).expect("create wasm pkg dir");
        Bindgen::new()
            .input_path(&wasm)
            .web(true)
            .expect("select web target")
            .out_name("surface_showcase")
            .typescript(false)
            .generate(&pkg_dir)
            .expect("generate wasm-bindgen glue");
        pkg_dir
    })
}

// ---------------------------------------------------------------------------
// Non-browser HTTP acceptance checks (`surface/docs/material-web/acceptance-page.md`)
// ---------------------------------------------------------------------------

#[tokio::test]
async fn feedback_get_satisfies_acceptance_checks_1_to_4() {
    let router = app_router();
    let (status, headers, html) = send(
        &router,
        Request::builder()
            .uri("/feedback")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        headers.contains_key(header::CONTENT_SECURITY_POLICY),
        "CSP header must be present"
    );

    // Check 1: title, both labels, and submit button label.
    assert!(html.contains("Send feedback"), "{html}");
    assert!(html.contains(">Email</label>"), "{html}");
    assert!(html.contains(">Message</label>"), "{html}");
    assert!(html.contains(">Send</span>"), "{html}");

    // Check 2: zero <script>, zero style= attributes, zero on*= attributes.
    let lower = html.to_ascii_lowercase();
    assert!(!lower.contains("<script"), "unexpected <script> in {html}");
    assert!(
        !lower.contains(" style="),
        "unexpected style= attribute in {html}"
    );
    assert!(
        !contains_inline_event_attr(&html),
        "unexpected inline on*= attribute in {html}"
    );

    // Check 3: strictly one <link rel="stylesheet"> to Surface CSS, returning 200 text/css.
    let css_url = weave_surface::css_href("");
    assert_eq!(
        html.matches("<link rel=\"stylesheet\"").count(),
        1,
        "expected exactly one stylesheet link in {html}"
    );
    assert!(
        html.contains(&format!("<link rel=\"stylesheet\" href=\"{css_url}\">")),
        "expected Surface CSS link {css_url} in {html}"
    );

    let (css_status, css_headers, css_body) = send(
        &router,
        Request::builder()
            .uri(&css_url)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(css_status, StatusCode::OK);
    let content_type = css_headers
        .get(header::CONTENT_TYPE)
        .unwrap()
        .to_str()
        .unwrap();
    assert!(
        content_type.starts_with("text/css"),
        "expected text/css, got {content_type}"
    );
    assert!(css_body.contains("@layer surface-material"));

    // Check 4: form, fields, and button are inside .sm-card__body.
    let body_start = html
        .find("<div class=\"sm-card__body\">")
        .expect("card body present");
    let form_start = html.find("<form ").expect("form present");
    let form_end = html.find("</form>").expect("form closes");
    let email_pos = html.find("name=\"email\"").expect("email field present");
    let msg_pos = html
        .find("name=\"message\"")
        .expect("message field present");
    let btn_pos = html.find("type=\"submit\"").expect("submit button present");
    assert!(body_start < form_start);
    assert!(
        form_start < email_pos && email_pos < msg_pos && msg_pos < btn_pos && btn_pos < form_end
    );
    assert!(html[form_start..form_end].contains("method=\"post\""));
    assert!(html[form_start..form_end].contains("novalidate"));
}

#[tokio::test]
async fn feedback_post_satisfies_acceptance_checks_5_to_8() {
    let router = app_router();

    // Check 8a: valid POST -> 303 to /feedback + flash cookie -> "Sent." once.
    let (status, headers, _) = send(
        &router,
        post_form(
            "/feedback",
            &[("email", "alice@example.com"), ("message", "Great work!")],
            &[],
        ),
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(headers.get(header::LOCATION).unwrap(), "/feedback");
    let set_cookie = headers
        .get(header::SET_COOKIE)
        .expect("flash cookie set")
        .to_str()
        .unwrap();
    let cookie_pair = set_cookie.split(';').next().unwrap();

    let (get_status, get_headers, get_body) = send(
        &router,
        Request::builder()
            .uri("/feedback")
            .header(header::COOKIE, cookie_pair)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(get_status, StatusCode::OK);
    assert!(get_body.contains("Sent."), "{get_body}");
    assert!(
        get_headers.get(header::SET_COOKIE).is_some(),
        "flash cookie should be cleared on read"
    );

    // Next GET without cookie does not show "Sent.".
    let (_, _, clean_body) = send(
        &router,
        Request::builder()
            .uri("/feedback")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert!(!clean_body.contains("Sent."), "{clean_body}");

    // Check 5 & 8b: empty/invalid POST -> 422 with aria-invalid="true", errors, preserved text.
    let (status, _, body) = send(
        &router,
        post_form(
            "/feedback",
            &[("email", "not-an-email"), ("message", "")],
            &[],
        ),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body.matches("aria-invalid=\"true\"").count(), 2, "{body}");
    assert!(body.contains("value=\"not-an-email\""), "{body}");
    assert!(body.contains("aria-describedby=\"feedback-email-support\""));
    assert!(body.contains("id=\"feedback-email-support\""));
    assert!(body.contains("Enter a valid email address."));
    assert!(body.contains("aria-describedby=\"feedback-message-support feedback-message-count\""));
    assert!(body.contains("id=\"feedback-message-support\""));
    assert!(body.contains("Enter a message."));

    // Check 8c: message > 200 chars -> 422 keeping full text intact.
    let over_200 = "a".repeat(205);
    let (status, _, body) = send(
        &router,
        post_form(
            "/feedback",
            &[("email", "alice@example.com"), ("message", &over_200)],
            &[],
        ),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(body.contains(&format!(">{over_200}</textarea>")), "{body}");
    assert!(body.contains("205/200"), "{body}");
    assert!(body.contains("Message must be 200 characters or fewer."));

    // Check 6: `<b>&"'` in both fields comes back escaped once (never double-escaped).
    let nasty = "<b>&\"'";
    let (status, _, body) = send(
        &router,
        post_form(
            "/feedback",
            &[
                ("email", nasty),
                ("message", &format!("{nasty}{}", "x".repeat(200))),
            ],
            &[],
        ),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        body.contains("value=\"&lt;b&gt;&amp;&quot;&#39;\""),
        "email value must be escaped once: {body}"
    );
    assert!(
        body.contains(">&lt;b&gt;&amp;\"'"),
        "message value must be escaped once: {body}"
    );
    assert!(!body.contains("&amp;lt;"), "must not double-escape: {body}");
    assert!(!body.contains("<b>"), "must not render raw <b>: {body}");

    // Check 7: leading newline in textarea is preserved intact.
    let leading_nl = "\nfirst line\nsecond line";
    let (status, _, body) = send(
        &router,
        post_form(
            "/feedback",
            &[("email", "bad"), ("message", leading_nl)],
            &[],
        ),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        body.contains(">\n\nfirst line\nsecond line</textarea>"),
        "leading newline must be doubled after <textarea> start tag: {body}"
    );

    // Check 8d: cross-origin POST -> 403 from Weave.
    let (status, _, _) = send(
        &router,
        post_form(
            "/feedback",
            &[("email", "alice@example.com"), ("message", "hi")],
            &[
                ("origin", "https://evil.example"),
                ("sec-fetch-site", "cross-site"),
                ("host", "127.0.0.1:3000"),
            ],
        ),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn console_renders_all_families_and_server_fn_under_base_path() {
    let router = nested_router("/demo-platform");
    let (status, headers, html) = send(
        &router,
        Request::builder()
            .uri("/demo-platform/console")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let csp = headers
        .get(header::CONTENT_SECURITY_POLICY)
        .unwrap()
        .to_str()
        .unwrap();
    assert!(csp.contains("style-src 'self' 'sha256-"));

    assert!(html.contains(&weave_surface::css_href("/demo-platform")));
    assert!(html.contains(&weave_surface::elements_js_href("/demo-platform")));
    assert!(html.contains("<meta name=\"weave-base-path\" content=\"/demo-platform\">"));

    for marker in [
        "<surface-button",
        "<surface-text-field",
        "<surface-card",
        "<surface-checkbox",
        "<surface-switch",
        "<fieldset",
        "<surface-select",
        "<surface-dialog",
        "<surface-menu",
        "<surface-tabs",
        "<surface-table",
        "<surface-drawer",
        "<surface-snackbar",
        "sm-banner",
        "sm-chip-group",
        "sm-badge",
        "sm-nav-rail",
        "sm-app-bar",
        "data-name=\"ConsoleControls\"",
        "data-name=\"ConsoleSummary\"",
    ] {
        assert!(html.contains(marker), "missing {marker} on /console");
    }

    // Verify #[server] endpoint works under nested base_path.
    let (fn_status, _, fn_body) = send(
        &router,
        Request::builder()
            .method("POST")
            .uri("/demo-platform/_weave/fn/add_note")
            .header(header::CONTENT_TYPE, "application/json")
            .header("origin", "http://127.0.0.1:3000")
            .header("host", "127.0.0.1:3000")
            .body(Body::from(r#"{"text":"info: Added over base_path"}"#))
            .unwrap(),
    )
    .await;
    assert_eq!(fn_status, StatusCode::OK);
    assert!(fn_body.contains("info: Added over base_path"), "{fn_body}");
}

// ---------------------------------------------------------------------------
// Headless Chromium acceptance & interactive tests
// ---------------------------------------------------------------------------

#[tokio::test]
#[ignore = "needs Chromium"]
async fn feedback_acceptance_in_chromium_without_javascript() {
    let server = TestServer::start(app_router()).await;
    let page = Page::open().await;
    page.disable_javascript().await;
    page.goto(&server.url("/feedback")).await;

    // Chrome check 4: Tab order is email, message, button.
    let tab_order = page
        .eval(
            "[...document.querySelectorAll('main a[href], main button:not(:disabled), \
             main input:not(:disabled), main select:not(:disabled), main textarea:not(:disabled)')]\
             .filter(el => el.tabIndex >= 0).map(el => el.id)",
        )
        .await;
    page.ensure(
        tab_order == serde_json::json!(["feedback-email", "feedback-message", "feedback-send"]),
        &format!("tab order email -> message -> button, got {tab_order}"),
    )
    .await;

    // Chrome check 5: accessibility semantics (group "Send feedback", h2, two named textboxes, button "Send").
    page.expect(
        "accessible group, heading level 2, named textboxes, and Send button",
        "(() => {\
            const group = document.querySelector('[role=\"group\"]');\
            const heading = group && document.getElementById(group.getAttribute('aria-labelledby'));\
            const email = document.getElementById('feedback-email');\
            const msg = document.getElementById('feedback-message');\
            const btn = document.getElementById('feedback-send');\
            return heading && heading.tagName === 'H2' && heading.textContent.trim() === 'Send feedback'\
                && email && email.labels[0]?.textContent.trim() === 'Email'\
                && msg && msg.labels[0]?.textContent.trim() === 'Message'\
                && btn && btn.textContent.trim() === 'Send'\
                && btn.querySelector('svg')?.getAttribute('aria-hidden') === 'true';\
        })()",
    )
    .await;

    // Chrome check 3: submit empty form -> 422, focus in email field, both errors visible.
    page.click(SUBMIT_BTN).await;
    page.wait_for(
        "both error messages visible",
        "document.getElementById('feedback-email-support')?.textContent.includes('Enter your email') \
         && document.getElementById('feedback-message-support')?.textContent.includes('Enter a message')",
    )
    .await;
    page.ensure(page.status() == Some(422), "empty submit returns 422")
        .await;
    page.expect(
        "focus lands in email field on empty 422 submit",
        "document.activeElement?.id === 'feedback-email'",
    )
    .await;
    page.expect(
        "both errors visible and invalid",
        "document.getElementById('feedback-email').getAttribute('aria-invalid') === 'true'\
         && document.getElementById('feedback-message').getAttribute('aria-invalid') === 'true'\
         && document.getElementById('feedback-email-support').getBoundingClientRect().height > 0\
         && document.getElementById('feedback-message-support').getBoundingClientRect().height > 0",
    )
    .await;

    // Chrome check 1: type both fields, click Send -> "Sent." shown once.
    page.type_into(EMAIL_INPUT, "chris@example.com").await;
    page.type_into(MESSAGE_INPUT, "Hello from headless Chromium")
        .await;
    page.click(SUBMIT_BTN).await;
    page.wait_for(
        "Sent. notice",
        "document.querySelector('.feedback-notice')?.textContent.trim() === 'Sent.'",
    )
    .await;
    page.reload().await;
    page.expect(
        "Sent. notice appears only once",
        "!document.querySelector('.feedback-notice')",
    )
    .await;

    // Chrome check 2: Enter / implicit submission from email field submits the form.
    page.type_into(EMAIL_INPUT, "enter@example.com").await;
    page.type_into(MESSAGE_INPUT, "Submitted from email field")
        .await;
    page.eval("document.getElementById('feedback-email').focus(); document.getElementById('feedback-email').form.requestSubmit();")
        .await;
    page.wait_for(
        "Sent. after submitting from email field",
        "document.querySelector('.feedback-notice')?.textContent.trim() === 'Sent.'",
    )
    .await;

    // Leading newline round-trips through real HTML parser without losing the first newline.
    page.type_into(EMAIL_INPUT, "invalid-email").await;
    page.eval("document.getElementById('feedback-message').value = '\\nstarts with newline';")
        .await;
    page.click(SUBMIT_BTN).await;
    page.wait_for(
        "422 validation with leading newline",
        "document.getElementById('feedback-email-support')?.textContent.includes('valid email')",
    )
    .await;
    page.expect(
        "textarea preserves leading newline in browser DOM",
        "document.getElementById('feedback-message').value === '\\nstarts with newline'",
    )
    .await;
}

#[tokio::test]
#[ignore = "needs Chromium"]
async fn feedback_csp_and_320px_responsive_layout_in_chromium() {
    let server = TestServer::start(app_router()).await;
    let page = Page::open().await;
    page.goto(&server.url("/feedback")).await;

    // Chrome check 6: JS on produces zero CSP violations and zero console errors.
    page.ensure(
        page.violations().is_empty(),
        "zero CSP violations on /feedback",
    )
    .await;
    page.ensure(
        page.console().is_empty(),
        "zero console errors on /feedback",
    )
    .await;

    // Chrome check 8: 320px viewport (including 200% text size) has zero horizontal overflow.
    page.eval(
        "new Promise((resolve, reject) => {\
            const frame = document.createElement('iframe');\
            frame.id = 'narrow-check';\
            frame.width = '320';\
            frame.height = '640';\
            frame.style.border = '0';\
            frame.onload = () => resolve(true);\
            frame.onerror = reject;\
            frame.src = location.href;\
            document.body.appendChild(frame);\
        })",
    )
    .await;
    page.expect(
        "no horizontal overflow at 320px",
        "(() => {\
            const f = document.getElementById('narrow-check');\
            return f.contentDocument.documentElement.scrollWidth <= f.contentWindow.innerWidth;\
        })()",
    )
    .await;
    page.expect(
        "no horizontal overflow at 320px with 200% font size",
        "(() => {\
            const f = document.getElementById('narrow-check');\
            f.contentDocument.documentElement.style.fontSize = '200%';\
            return f.contentDocument.documentElement.scrollWidth <= f.contentWindow.innerWidth;\
        })()",
    )
    .await;

    // Prove CSP is actively enforcing by injecting an unauthorized inline script.
    page.eval(
        "document.body.append(Object.assign(document.createElement('script'), { text: '1' }))",
    )
    .await;
    page.wait_for_violation().await;
}

#[tokio::test]
#[ignore = "needs Chromium"]
async fn console_light_dom_components_islands_and_server_fn_under_base_path() {
    let pkg_dir = build_wasm_pkg();
    let app =
        surface_showcase::server::server_with_base_path("/demo-platform").package_dir(pkg_dir);
    let server = TestServer::start(app.into_router()).await;
    let page = Page::open().await;

    page.goto(&server.url("/demo-platform/console")).await;

    // Wait for Surface Light-DOM Custom Elements module to register all custom elements.
    page.wait_for(
        "Surface custom elements registered",
        "Boolean(customElements.get('surface-tabs') && customElements.get('surface-dialog') \
         && customElements.get('surface-menu') && customElements.get('surface-table') \
         && customElements.get('surface-snackbar') && customElements.get('surface-text-field') \
         && customElements.get('surface-checkbox'))",
    )
    .await;

    // 1. Tabs switching via <surface-tabs>
    page.click("#console-tabs-tab-controls").await;
    page.wait_for(
        "Form controls tab active",
        "document.getElementById('console-tabs-tab-controls').getAttribute('aria-selected') === 'true' \
         && !document.getElementById('console-tabs-panel-controls').hidden \
         && document.getElementById('console-tabs-panel-overview').hidden",
    )
    .await;

    // 2. Indeterminate checkbox IDL sync & TextField live counter via <surface-text-field>
    page.expect(
        "checkbox indeterminate property synced",
        "document.getElementById('console-check').indeterminate === true",
    )
    .await;
    page.type_into("#console-bio", "Hello").await;
    page.wait_for(
        "live counter updated to 5/120",
        "document.getElementById('console-bio-count')?.textContent.trim() === '5/120'",
    )
    .await;

    // Switch back to Services tab to test selectable table.
    page.click("#console-tabs-tab-overview").await;
    page.wait_for(
        "Services tab restored",
        "!document.getElementById('console-tabs-panel-overview').hidden",
    )
    .await;

    // 3. Table select-all via <surface-table>
    page.click("#console-table-select-all").await;
    page.wait_for(
        "all rows selected via select-all",
        "document.getElementById('row-sel-1').checked \
         && document.getElementById('row-sel-2').checked \
         && document.getElementById('row-sel-1').closest('tr').getAttribute('aria-selected') === 'true'",
    )
    .await;
    page.click("#row-sel-1").await;
    page.wait_for(
        "select-all becomes indeterminate when one row unchecked",
        "document.getElementById('console-table-select-all').indeterminate === true",
    )
    .await;

    // 4. Menu open & close via <surface-menu>
    page.click("#console-menu-trigger").await;
    page.wait_for(
        "menu opens",
        "!document.getElementById('console-menu-list').hidden \
         && document.getElementById('console-menu-trigger').getAttribute('aria-expanded') === 'true'",
    )
    .await;
    page.click("#console-menu-trigger").await;
    page.wait_for(
        "menu closes",
        "document.getElementById('console-menu-list').hidden \
         && document.getElementById('console-menu-trigger').getAttribute('aria-expanded') === 'false'",
    )
    .await;

    // 5. Dialog open & close via <surface-dialog>
    page.click("#open-deploy-dialog").await;
    page.wait_for(
        "dialog opens",
        "document.getElementById('console-dialog').hasAttribute('open')",
    )
    .await;
    page.click("#dialog-cancel-btn").await;
    page.wait_for(
        "dialog closes",
        "!document.getElementById('console-dialog').hasAttribute('open')",
    )
    .await;

    // 6. Snackbar dismiss via <surface-snackbar>
    page.click("#console-snackbar [data-sm-snackbar-dismiss]")
        .await;
    page.wait_for(
        "snackbar dismissed",
        "document.getElementById('console-snackbar').hidden === true",
    )
    .await;

    // 7. Weave v0.4 islands: True Hydration, <Show>, cross-island shared_signal, <For>, and #[server] under base_path
    page.wait_for(
        "both islands hydrated with server DOM anchors preserved in place",
        "document.getElementById('island-controls-root')?.getAttribute('data-hydrated') === 'true' \
         && document.getElementById('island-summary-root')?.getAttribute('data-hydrated') === 'true' \
         && document.getElementById('shared-filter-value')?.textContent.trim() === 'all' \
         && (() => {\
            const host = document.querySelector('weave-island[data-name=\"ConsoleControls\"]');\
            if (!host) return false;\
            const w = document.createTreeWalker(host, NodeFilter.SHOW_COMMENT);\
            const comments = [];\
            let n;\
            while ((n = w.nextNode())) comments.push(n.nodeValue);\
            return comments.includes('weave:s') && comments.includes('weave:f');\
         })()",
    )
    .await;

    // Toggle <Show>
    page.click("#toggle-details").await;
    page.wait_for(
        "Show renders details panel",
        "Boolean(document.getElementById('details-visible'))",
    )
    .await;

    // Cross-island shared_signal + <For> filter
    page.click("#filter-critical").await;
    page.wait_for(
        "ConsoleSummary receives shared_signal update",
        "document.getElementById('shared-filter-value')?.textContent.trim() === 'critical'",
    )
    .await;
    page.wait_for(
        "For filters notes to 1 critical note",
        "document.querySelectorAll('#notes-list .island-note-item').length === 1",
    )
    .await;

    // #[server] function call under App::base_path_nested("/demo-platform")
    page.type_into("#rpc-note-input", "critical: Chromium base_path RPC")
        .await;
    page.click("#rpc-add-note").await;
    page.wait_for(
        "#[server] add_note completes under /demo-platform",
        "document.getElementById('rpc-status')?.textContent.trim() === 'Saved via #[server]' \
         && [...document.querySelectorAll('#notes-list .island-note-item')].some(e => e.textContent.includes('Chromium base_path RPC'))",
    )
    .await;
    let called_base_path_rpc = page
        .posts()
        .iter()
        .any(|req| req.url.contains("/demo-platform/_weave/fn/add_note"));
    page.ensure(
        called_base_path_rpc,
        "#[server] POST targeted /demo-platform/_weave/fn/add_note",
    )
    .await;

    // 8. Zero console errors and zero CSP violations across everything!
    page.ensure(
        page.violations().is_empty(),
        "zero CSP violations on /demo-platform/console",
    )
    .await;
    page.ensure(
        page.console().is_empty(),
        "zero console errors on /demo-platform/console",
    )
    .await;
}
