//! Also compiled as a standalone consumer by scripts/check-downstream.py.
use weave::View;
use weave_surface::{DatePickerOptions, date_picker};

pub fn date_field() -> View {
    date_picker(DatePickerOptions::new(
        "ship-date",
        "ship_date",
        "Ship date",
    ))
    .unwrap()
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use axum::body::{Body, to_bytes};
    use axum::http::{Request, header};
    use tower::ServiceExt;
    use weave_surface::{
        assets_router, css_href, elements_js_href, surface_scripts, surface_styles,
    };

    #[tokio::test]
    async fn renders_and_serves_the_right_assets_under_a_prefix() {
        let root = "/ops/demo";
        let app = weave::App::new()
            .route("/review", |request| async move {
                let base = request.base_path();
                weave::view! {
                    <html><head>{surface_styles(base)}{surface_scripts(base)}</head>
                    <body><main>{date_field()}</main></body></html>
                }
            })
            .merge(assets_router())
            .base_path_nested(root)
            .into_router();
        let get = |path: &str| {
            let request = Request::builder().uri(path).body(Body::empty()).unwrap();
            app.clone().oneshot(request)
        };
        let page = get("/ops/demo/review").await.unwrap();
        assert!(page.status().is_success());
        let text =
            String::from_utf8(to_bytes(page.into_body(), 1 << 20).await.unwrap().to_vec()).unwrap();
        assert!(text.contains("Ship date") && text.contains("ship-date"));
        assert!(!text.contains("<canvas"));
        for (url, mime, expected) in [
            (
                css_href(root),
                "text/css",
                weave_surface::html::COMBINED_MIN_CSS,
            ),
            (
                elements_js_href(root),
                "text/javascript",
                weave_surface::html::ELEMENTS_MIN_JS,
            ),
        ] {
            assert!(url.starts_with("/ops/demo/_surface/") && text.contains(&url));
            let response = get(&url).await.unwrap();
            assert!(response.status().is_success());
            assert!(
                response.headers()[header::CONTENT_TYPE]
                    .to_str()
                    .unwrap()
                    .starts_with(mime)
            );
            assert!(
                response.headers()[header::CACHE_CONTROL]
                    .to_str()
                    .unwrap()
                    .contains("immutable")
            );
            let body = to_bytes(response.into_body(), 4 << 20).await.unwrap();
            assert!(!body.is_empty() && body.as_ref() == expected.as_bytes());
            assert_eq!(
                get(url.strip_prefix(root).unwrap()).await.unwrap().status(),
                404
            );
        }
    }
}
