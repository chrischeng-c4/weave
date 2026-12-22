//! Asset paths, `<Head>` helpers, seed theme `<style>`, and SSR axum routes.

#[cfg(feature = "ssr")]
use axum::Router;
#[cfg(feature = "ssr")]
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
#[cfg(feature = "ssr")]
use axum::response::IntoResponse;
#[cfg(feature = "ssr")]
use axum::routing::get;
use surface_material_html::{COMBINED_MIN_CSS_HASH, ELEMENTS_MIN_JS_HASH, theme_css_from_seed};
use weave_view::{View, el};

#[cfg(feature = "ssr")]
const IMMUTABLE_CACHE: &str = "public, max-age=31536000, immutable";

fn css_route_path() -> String {
    format!("/_surface/surface-material.{COMBINED_MIN_CSS_HASH}.css")
}

fn elements_js_route_path() -> String {
    format!("/_surface/surface-elements.{ELEMENTS_MIN_JS_HASH}.js")
}

fn join_base_path(base_path: &str, asset_path: &str) -> String {
    let trimmed = base_path.trim().trim_matches('/');
    if trimmed.is_empty() {
        return asset_path.to_owned();
    }
    let segments: Vec<&str> = trimmed.split('/').filter(|s| !s.is_empty()).collect();
    if segments.is_empty() {
        asset_path.to_owned()
    } else {
        format!("/{}{asset_path}", segments.join("/"))
    }
}

/// Returns the public href for the hashed Surface Material stylesheet,
/// respecting Weave's `base_path`.
///
/// Pass `""` (or `request.base_path()`) when served at the site root, or
/// `"/prefix"` when mounted under a subpath.
pub fn css_href(base_path: &str) -> String {
    join_base_path(base_path, &css_route_path())
}

/// Returns the public href for the hashed Surface Light-DOM Custom Elements
/// ES module, respecting Weave's `base_path`.
pub fn elements_js_href(base_path: &str) -> String {
    join_base_path(base_path, &elements_js_route_path())
}

/// Renders a `<link rel="stylesheet" href="...">` element for the Surface CSS.
pub fn surface_styles(base_path: &str) -> View {
    el("link")
        .attr("rel", "stylesheet")
        .attr("href", css_href(base_path))
        .into()
}

/// Renders a `<script type="module" src="...">` element for Surface's Light-DOM
/// Custom Elements progressive enhancement script.
pub fn surface_scripts(base_path: &str) -> View {
    el("script")
        .attr("type", "module")
        .attr("src", elements_js_href(base_path))
        .into()
}

/// Renders an inline `<style>` element defining a custom Material 3 theme from
/// a `0xRRGGBB` seed color.
///
/// Weave automatically SHA-256 hashes `<style>` elements written by server
/// views into the `Content-Security-Policy` header.
pub fn theme_style(seed: u32) -> View {
    el("style").child(theme_css_from_seed(seed)).into()
}

/// Props for [`SurfaceStyles`].
pub struct SurfaceStylesProps {
    /// Weave `base_path` (for example `""` or `request.base_path()`).
    pub base_path: String,
}

/// Component rendering `<link rel="stylesheet" href="...">` for Surface CSS.
///
/// Use inside `<Head>` in `weave::view!`:
/// `<SurfaceStyles base_path=request.base_path()/>` or `<SurfaceStyles base_path=""/>`.
#[allow(non_snake_case)]
pub fn SurfaceStyles(props: SurfaceStylesProps) -> View {
    surface_styles(&props.base_path)
}

/// Props for [`SurfaceScripts`].
pub struct SurfaceScriptsProps {
    /// Weave `base_path` (for example `""` or `request.base_path()`).
    pub base_path: String,
}

/// Component rendering `<script type="module" src="...">` for Surface's
/// Light-DOM Custom Elements.
///
/// Omit this component on zero-JS pages. Include it on interactive pages to
/// progressively enhance dialogs, menus, tabs, selectable tables, drawers,
/// snackbars, indeterminate checkboxes, and live text-field counters.
#[allow(non_snake_case)]
pub fn SurfaceScripts(props: SurfaceScriptsProps) -> View {
    surface_scripts(&props.base_path)
}

/// Returns an axum [`Router`] serving the hashed Surface CSS and Light-DOM
/// Custom Elements JS assets with immutable cache headers.
///
/// Merge it into your Weave app via `app().merge(weave_surface::assets_router())`.
/// When the app uses `App::base_path_nested`, Weave nests merged routes
/// automatically under the configured prefix.
#[cfg(feature = "ssr")]
pub fn assets_router() -> Router {
    Router::new()
        .route(&css_route_path(), get(serve_css))
        .route(&elements_js_route_path(), get(serve_elements_js))
}

#[cfg(feature = "ssr")]
async fn serve_css() -> impl IntoResponse {
    (
        [
            (CONTENT_TYPE, "text/css; charset=utf-8"),
            (CACHE_CONTROL, IMMUTABLE_CACHE),
        ],
        surface_material_html::COMBINED_MIN_CSS,
    )
}

#[cfg(feature = "ssr")]
async fn serve_elements_js() -> impl IntoResponse {
    (
        [
            (CONTENT_TYPE, "text/javascript; charset=utf-8"),
            (CACHE_CONTROL, IMMUTABLE_CACHE),
        ],
        surface_material_html::ELEMENTS_MIN_JS,
    )
}
