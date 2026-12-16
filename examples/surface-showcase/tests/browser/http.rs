//! Non-browser HTTP acceptance checks for `/feedback` and `/demo-platform/console`.

use axum::body::Body;
use axum::http::{Request, StatusCode, header};

use crate::support::{app_router, contains_inline_event_attr, nested_router, post_form, send};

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

    assert!(html.contains("Send feedback"), "{html}");
    assert!(html.contains(">Email</label>"), "{html}");
    assert!(html.contains(">Message</label>"), "{html}");
    assert!(html.contains(">Send</span>"), "{html}");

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

    let (_, _, clean_body) = send(
        &router,
        Request::builder()
            .uri("/feedback")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert!(!clean_body.contains("Sent."), "{clean_body}");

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
    assert!(body.contains("Enter a valid email address."));
    assert!(body.contains("Enter a message."));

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
    assert!(body.contains("value=\"&lt;b&gt;&amp;&quot;&#39;\""));
    assert!(body.contains(">&lt;b&gt;&amp;\"'"));
    assert!(!body.contains("&amp;lt;"));
    assert!(!body.contains("<b>"));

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
    assert!(body.contains(">\n\nfirst line\nsecond line</textarea>"));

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
async fn console_renders_all_40_families_and_server_fn_under_base_path() {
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
        "<surface-icon-button",
        "<surface-segmented-button",
        "<surface-button-group",
        "<surface-split-button",
        "<surface-fab-menu",
        "<surface-text-field",
        "<surface-card",
        "<surface-checkbox",
        "<surface-switch",
        "<fieldset",
        "<surface-select",
        "<surface-slider",
        "<surface-scroll-field",
        "<surface-search",
        "<surface-dialog",
        "<surface-menu",
        "<surface-sheet",
        "<surface-carousel",
        "<surface-list",
        "<surface-tooltip",
        "<surface-tabs",
        "<surface-toolbar",
        "<surface-table",
        "<surface-drawer",
        "<surface-snackbar",
        "<surface-date-picker",
        "<surface-time-picker",
        "sm-fab",
        "sm-divider",
        "sm-banner",
        "sm-chip-group",
        "sm-badge",
        "sm-progress",
        "sm-loading",
        "sm-nav-bar",
        "sm-nav-rail",
        "sm-app-bar",
        "data-name=\"ThemeControls\"",
        "data-name=\"ConsoleControls\"",
        "data-name=\"ConsoleSummary\"",
    ] {
        assert!(html.contains(marker), "missing {marker} on /console");
    }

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
