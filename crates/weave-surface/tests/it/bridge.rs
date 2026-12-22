use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use tower::ServiceExt;
use weave::{App, Csp, Head, HeadProps, PageRequest, Security, View, render, view};
use weave_surface::{
    COMBINED_MIN_CSS_HASH, DENSITY_ATTR, Density, ELEMENTS_MIN_JS_HASH, MOTION_ATTR, MotionScheme,
    SurfaceScripts, SurfaceScriptsProps, SurfaceStyles, SurfaceStylesProps, TARGET_ATTR,
    TargetMode, TextFieldLines, TextFieldOptions, WeaveHandler, WeaveHost, assets_router, css_href,
    elements_js_href, event_name, text_field, theme_style,
};

fn assert_send<T: Send>() {}

#[test]
fn weave_host_nodes_and_handlers_are_send_on_server() {
    assert_send::<WeaveHost>();
    assert_send::<WeaveHandler>();
    assert_send::<weave_surface::html::Node<WeaveHost>>();
    assert_send::<View>();
}

#[test]
fn event_names_cover_all_surface_events() {
    use weave_surface::html::Event;
    assert_eq!(event_name(Event::Click), Some("click"));
    assert_eq!(event_name(Event::Input), Some("input"));
    assert_eq!(event_name(Event::Change), Some("change"));
    assert_eq!(event_name(Event::Submit), Some("submit"));
    assert_eq!(event_name(Event::Close), Some("close"));
    assert_eq!(event_name(Event::Toggle), Some("toggle"));
    assert_eq!(event_name(Event::KeyDown), Some("keydown"));
}

#[test]
fn density_motion_and_target_tokens_are_reexported() {
    assert_eq!(DENSITY_ATTR, "data-sm-density");
    assert_eq!(MOTION_ATTR, "data-sm-motion");
    assert_eq!(TARGET_ATTR, "data-sm-target");
    assert_eq!(Density::Compact.as_str(), "-2");
    assert_eq!(MotionScheme::default(), MotionScheme::Expressive);
    assert_eq!(MotionScheme::Standard.as_str(), "standard");
    assert_eq!(TargetMode::Auto.as_str(), "auto");
}

#[test]
fn to_view_escapes_once_and_preserves_textarea_leading_newline() {
    let nasty = "<b>&\"'";
    let email = text_field(
        TextFieldOptions::new("f-email", "email", "Email")
            .value(nasty)
            .error(nasty),
    )
    .expect("valid text field");
    let email_html = render(email).html;
    assert!(email_html.contains("value=\"&lt;b&gt;&amp;&quot;&#39;\""));
    assert!(email_html.contains("&lt;b&gt;&amp;\"'"));
    assert!(!email_html.contains("&amp;lt;"));
    assert!(email_html.contains("aria-invalid=\"true\""));

    let msg = text_field(
        TextFieldOptions::new("f-msg", "message", "Message")
            .lines(TextFieldLines::Grow)
            .value("\nfirst line"),
    )
    .expect("valid textarea");
    let msg_html = render(msg).html;
    // Weave adds one extra `\n` immediately after `<textarea ...>` when the
    // value begins with `\n` so HTML parsers preserve the leading line break.
    assert!(
        msg_html.contains(">\n\nfirst line</textarea>"),
        "expected preserved leading newline in textarea: {msg_html}"
    );
}

#[test]
fn href_helpers_respect_base_path() {
    let expected_css = format!("/_surface/surface-material.{COMBINED_MIN_CSS_HASH}.css");
    let expected_js = format!("/_surface/surface-elements.{ELEMENTS_MIN_JS_HASH}.js");

    assert_eq!(css_href(""), expected_css);
    assert_eq!(css_href("/"), expected_css);
    assert_eq!(
        css_href("/demo-platform"),
        format!("/demo-platform{expected_css}")
    );
    assert_eq!(
        css_href("/demo-platform/"),
        format!("/demo-platform{expected_css}")
    );
    assert_eq!(css_href("demo/sub/"), format!("/demo/sub{expected_css}"));

    assert_eq!(elements_js_href(""), expected_js);
    assert_eq!(
        elements_js_href("/demo-platform"),
        format!("/demo-platform{expected_js}")
    );
}

#[test]
fn styles_and_scripts_components_render_in_head() {
    let doc = view! {
        <html>
            <head>
                <SurfaceStyles base_path="/demo"/>
                <SurfaceScripts base_path="/demo"/>
            </head>
            <body>
                <p>"hi"</p>
            </body>
        </html>
    };
    let html = render(doc).html;
    assert!(html.contains(&format!(
        "<link rel=\"stylesheet\" href=\"{}\">",
        css_href("/demo")
    )));
    assert!(html.contains(&format!(
        "<script type=\"module\" src=\"{}\"></script>",
        elements_js_href("/demo")
    )));
}

#[tokio::test]
async fn assets_router_serves_hashed_css_and_js_with_immutable_cache() {
    let router = assets_router();

    let css_resp = router
        .clone()
        .oneshot(
            Request::builder()
                .uri(css_href(""))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(css_resp.status(), StatusCode::OK);
    assert_eq!(
        css_resp.headers().get(header::CONTENT_TYPE).unwrap(),
        "text/css; charset=utf-8"
    );
    assert_eq!(
        css_resp.headers().get(header::CACHE_CONTROL).unwrap(),
        "public, max-age=31536000, immutable"
    );
    let css_bytes = css_resp.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(
        std::str::from_utf8(&css_bytes).unwrap(),
        weave_surface::html::COMBINED_MIN_CSS
    );

    let js_resp = router
        .oneshot(
            Request::builder()
                .uri(elements_js_href(""))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(js_resp.status(), StatusCode::OK);
    assert_eq!(
        js_resp.headers().get(header::CONTENT_TYPE).unwrap(),
        "text/javascript; charset=utf-8"
    );
    assert_eq!(
        js_resp.headers().get(header::CACHE_CONTROL).unwrap(),
        "public, max-age=31536000, immutable"
    );
    let js_bytes = js_resp.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(
        std::str::from_utf8(&js_bytes).unwrap(),
        weave_surface::html::ELEMENTS_MIN_JS
    );
}

#[tokio::test]
async fn theme_style_is_hashed_by_weave_csp_and_assets_work_under_base_path() {
    let app = App::new()
        .base_path_nested("/demo-platform")
        .security(Security::new().csp(Csp::new()))
        .merge(assets_router())
        .route("/page", |req: PageRequest| async move {
            let base = req.base_path().to_owned();
            view! {
                <html>
                    <head>
                        <Head>
                            <SurfaceStyles base_path=base/>
                            {theme_style(0x00_6A_6A)}
                        </Head>
                    </head>
                    <body><p>"Themed"</p></body>
                </html>
            }
        })
        .into_router();

    let page_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/demo-platform/page")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(page_resp.status(), StatusCode::OK);
    let csp = page_resp
        .headers()
        .get(header::CONTENT_SECURITY_POLICY)
        .unwrap()
        .to_str()
        .unwrap()
        .to_owned();
    assert!(
        csp.contains("style-src 'self' 'sha256-"),
        "expected hashed theme <style> in CSP: {csp}"
    );
    let body = String::from_utf8(
        page_resp
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .to_vec(),
    )
    .unwrap();
    assert!(body.contains(&css_href("/demo-platform")));
    assert!(body.contains("--md-sys-color-primary"));

    let css_resp = app
        .oneshot(
            Request::builder()
                .uri(css_href("/demo-platform"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(css_resp.status(), StatusCode::OK);
}

#[test]
fn server_button_keeps_the_label_but_discards_browser_captures_immediately() {
    use std::{cell::Cell, rc::Rc};
    use weave_surface::{ButtonAction, ButtonOptions, button, on_event};

    let calls = Rc::new(Cell::new(0));
    let captured = Rc::clone(&calls);
    let listener = move |_| captured.set(captured.get() + 1);
    assert_eq!(Rc::strong_count(&calls), 2);
    let action = ButtonAction::Command(on_event(listener));
    assert_eq!(Rc::strong_count(&calls), 1);
    let view = button(ButtonOptions::new("export-file", "Export & save", action)).unwrap();
    let html = render(view).html;
    assert!(html.contains("id=\"export-file\""), "{html}");
    assert!(html.contains("Export &amp; save"), "{html}");
    assert!(!html.contains("onclick="), "{html}");
    assert_eq!(calls.get(), 0);
}
