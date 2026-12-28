use super::{
    __weave_server_fn_custom_add, App, Body, CACHE_CONTROL, CONTENT_TYPE, Csp, FORM, JSON,
    PageRequest, PageResult, Request, Security, ServiceExt, StatusCode, directive, fetch, form_app,
    get_from, guide, inline_app, policy_of, post, post_body, send, source_of, text, view,
};

fn interrupted() -> Body {
    let chunks = [
        Ok(axum::body::Bytes::from_static(b"partial")),
        Err(std::io::Error::other("interrupted test stream")),
    ];
    Body::from_stream(futures_util::stream::iter(chunks))
}

#[tokio::test]
async fn a_broken_stream_is_a_bad_request_for_forms_and_server_functions() {
    let (status, _, body) = post_body(form_app(), "/", &[FORM], interrupted()).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body, "400: the body cannot be read\n");

    let app = App::new().server_fn(__weave_server_fn_custom_add());
    let (status, headers, body) =
        post_body(app, "/_weave/fn/custom_add", &[JSON], interrupted()).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(text(&headers, CONTENT_TYPE), "application/json");
    assert_eq!(text(&headers, CACHE_CONTROL), "no-store");
    let error: weave::ServerFnError = serde_json::from_str(&body).unwrap();
    assert_eq!(error.status(), 400);
    assert_eq!(error.message(), "the body cannot be read");
}

#[tokio::test]
async fn a_worker_inherits_from_child_when_present_and_script_otherwise() {
    for (child, inherited) in [
        (false, "https://script.example"),
        (true, "https://child.example"),
    ] {
        let mut csp = Csp::new()
            .source("script-src", "https://script.example")
            .source("worker-src", "blob:")
            .source("frame-src", "https://frame.example");
        if child {
            csp = csp.source("child-src", "https://child.example");
        }
        let (policy, _) = policy_of(inline_app().security(Security::new().csp(csp)), "/").await;
        assert_eq!(
            directive(&policy, "worker-src"),
            ["'self'", inherited, "blob:"]
        );
        let frames = directive(&policy, "frame-src");
        assert_eq!(frames.contains(&"https://child.example"), child);
        assert!(!frames.contains(&"https://script.example"));
    }
}

#[tokio::test]
async fn a_policy_deduplicates_normalized_scripts_and_ignores_invalid_sources() {
    let csp = Csp::new()
        .source("", "https://invalid.example")
        .source("INVALID", "https://invalid.example")
        .source("img-src", "")
        .source("script-src-elem", "'unsafe-inline'");
    let app = App::new()
        .security(Security::new().csp(csp))
        .route("/", |_: PageRequest| async {
            view! {
                <html><head>
                    <script>"a();\rb();"</script>
                    <script>"a();\r\nb();"</script>
                </head><body></body></html>
            }
        });
    let (policy, _) = policy_of(app, "/").await;
    let hash = source_of("a();\nb();");
    assert_eq!(directive(&policy, "script-src"), ["'self'", hash.as_str()]);
    assert_eq!(
        directive(&policy, "script-src-elem"),
        ["'self'", "'unsafe-inline'"]
    );
    assert_eq!(directive(&policy, "img-src"), ["'self'", "data:"]);
    assert!(!policy.contains("invalid.example"));
}

#[tokio::test]
async fn incomplete_origins_and_unreadable_hosts_are_refused() {
    for origin in ["https:///", "http://:8000"] {
        let (status, _, _) = post(form_app(), "/", &[FORM, ("origin", origin)], "name=test").await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }
    let request = Request::post("/")
        .header("origin", "https://example.com")
        .header(
            "host",
            axum::http::HeaderValue::from_bytes(b"\xff").unwrap(),
        )
        .header(FORM.0, FORM.1)
        .body(Body::from("name=test"))
        .unwrap();
    let response = form_app().into_router().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn pages_keep_nonempty_success_and_server_error_responses() {
    for (code, expected) in [(201, 201), (204, 500), (205, 500), (503, 503)] {
        let app = App::new().route("/", move |_: PageRequest| async move {
            PageResult::from(view! { <p>"status body"</p> }).status(code)
        });
        let (status, _, body) = send(app, "/").await;
        assert_eq!(status.as_u16(), expected, "{code}");
        assert_eq!(body.contains("status body"), code == expected);
    }
}

#[tokio::test]
async fn malformed_cookie_fragments_do_not_hide_the_first_valid_value() {
    let app = App::new().route("/", |req: PageRequest| async move {
        let name = req.cookie("name").unwrap_or_default();
        view! { <p>{name}</p> }
    });
    let (_, _, body) = fetch(
        app,
        "/",
        &[("cookie", "flag; ; name=first%20one; name=second")],
    )
    .await;
    assert_eq!(body, b"<!DOCTYPE html><p>first one</p>");
}

#[tokio::test]
async fn nesting_at_root_keeps_assets_and_dev_reload_at_root() {
    let (status, body) = get_from(guide().base_path_nested("///").dev("test_build-1"), "/").await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains(r#"const b="test_build-1""#));
    assert!(body.contains(r#"EventSource("/_weave/dev/events")"#));
    let (status, _) = get_from(guide().base_path_nested("/"), "/style.css").await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = get_from(guide(), "/subdir%5Cstyle.css").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[test]
#[should_panic(expected = "invalid base_path")]
fn a_control_character_inside_a_path_prefix_is_rejected() {
    let _ = App::new().base_path("one\ttwo");
}

#[cfg(unix)]
#[tokio::test]
async fn files_with_pre_epoch_modification_times_still_serve_without_an_etag() {
    use std::time::{Duration, UNIX_EPOCH};
    let dir = std::env::temp_dir().join(format!("weave-pre-epoch-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("archive.txt");
    std::fs::write(&path, b"archived").unwrap();
    let file = std::fs::File::options().write(true).open(&path).unwrap();
    file.set_modified(UNIX_EPOCH - Duration::from_secs(10))
        .unwrap();
    let app = || App::new().public_dir(&dir).package_dir(&dir);
    for path in ["/archive.txt", "/_weave/archive.txt"] {
        for condition in [&[][..], &[("if-none-match", r#""old""#)][..]] {
            let (status, headers, body) = fetch(app(), path, condition).await;
            assert_eq!(status, StatusCode::OK);
            assert!(!headers.contains_key(super::ETAG));
            assert_eq!(body, b"archived");
        }
        // A wildcard tests for an existing representation, even without an ETag.
        let (status, headers, body) = fetch(app(), path, &[("if-none-match", "*")]).await;
        assert_eq!(status, StatusCode::NOT_MODIFIED, "{path}");
        assert!(!headers.contains_key(super::ETAG));
        assert!(body.is_empty());
        let response = app()
            .into_router()
            .oneshot(
                Request::head(path)
                    .header(super::IF_NONE_MATCH, "*")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::NOT_MODIFIED);
    }
    let (status, _, _) = fetch(app(), "/missing.txt", &[("if-none-match", "*")]).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
async fn one_server_function_distinguishes_an_empty_body_from_null_or_malformed_arguments() {
    use std::collections::BTreeMap;
    let path = "/_weave/fn/count";
    let route = weave::ServerFnRoute::new(path, |_, args: BTreeMap<String, u32>| async move {
        Ok(args.get("count").copied().unwrap_or(3))
    });
    for (payload, expected) in [("", 3), ("{}", 3), (r#"{"count":0}"#, 0)] {
        let (status, headers, body) =
            post(App::new().server_fn(route.clone()), path, &[JSON], payload).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(text(&headers, CACHE_CONTROL), "no-store");
        assert_eq!(body, expected.to_string());
    }
    for payload in ["null", " ", r#"{"count":"invalid"}"#] {
        let (status, headers, body) =
            post(App::new().server_fn(route.clone()), path, &[JSON], payload).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(text(&headers, CONTENT_TYPE), "application/json");
        let error: weave::ServerFnError = serde_json::from_str(&body).unwrap();
        assert_eq!(error.status(), 400);
    }
}

#[tokio::test]
async fn a_shared_action_can_only_be_installed_on_a_registered_page() {
    async fn save(request: PageRequest) -> weave::View {
        view! { <p>{request.form("name").unwrap_or_default().to_owned()}</p> }
    }
    let install = |path: &str| {
        App::new()
            .page("/edit", |_: PageRequest| async { weave::View::Empty }, &[])
            .action(path, save)
    };
    assert!(std::panic::catch_unwind(|| install("/other")).is_err());
    let (status, _, body) = post(install("/edit"), "/edit", &[FORM], "name=A%26B").await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("<p>A&amp;B</p>"));
}

#[tokio::test]
async fn a_panicking_layout_unwinds_the_request() {
    fn panicking_layout(_page: weave::View) -> weave::View {
        panic!("layout boom");
    }
    let router = App::new()
        .layout(panicking_layout)
        .route("/", |_: PageRequest| async {
            view! { <p>"ok"</p> }
        })
        .into_router();
    let request = Request::get("/").body(Body::empty()).unwrap();
    let joined = tokio::spawn(async move { router.oneshot(request).await }).await;
    let error = joined.expect_err("a panicking layout unwinds the request task");
    assert!(error.is_panic(), "{error}");
}
