//! The app: routes, a layout and the conversion to an axum router.

use std::collections::HashMap;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;

use axum::Router;
use axum::extract::{Query, RawPathParams};
use axum::http::header::LOCATION;
use axum::http::{HeaderMap, HeaderValue, StatusCode, Uri};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::get;
use weave_view::View;

use crate::assets;
use crate::document;
use crate::page::{PageRequest, PageResult};

type PageFuture = Pin<Box<dyn Future<Output = PageResult> + Send>>;
type Handler = Arc<dyn Fn(PageRequest) -> PageFuture + Send + Sync>;
type Layout = fn(View) -> View;

/// One page. Without `layouts`, the page uses the layout of the app.
struct Route {
    path: String,
    handler: Handler,
    layouts: Option<Vec<Layout>>,
}

/// The routes and settings of one app.
///
/// The generated function `app()` of an app crate builds it. Turn it into an
/// HTTP service with [`App::into_router`] or run it with [`crate::serve`].
pub struct App {
    routes: Vec<Route>,
    layout: Option<Layout>,
    package: Option<String>,
    package_dir: PathBuf,
}

impl Default for App {
    fn default() -> Self {
        Self::new()
    }
}

struct Shared {
    package: Option<String>,
}

impl App {
    /// An app without routes. The package folder comes from `WEAVE_PKG_DIR`, or is `pkg`.
    pub fn new() -> Self {
        let package_dir =
            std::env::var_os("WEAVE_PKG_DIR").map_or_else(|| "pkg".into(), Into::into);
        Self {
            routes: Vec::new(),
            layout: None,
            package: None,
            package_dir,
        }
    }

    /// Adds a page. `path` uses the axum syntax, for example `/blog/{slug}`.
    /// The page uses the layout that [`App::layout`] sets.
    #[must_use]
    pub fn route<H, F, R>(mut self, path: &str, page: H) -> Self
    where
        H: Fn(PageRequest) -> F + Send + Sync + 'static,
        F: Future<Output = R> + Send + 'static,
        R: Into<PageResult>,
    {
        self.routes.push(Route {
            path: path.to_owned(),
            handler: handler(page),
            layouts: None,
        });
        self
    }

    /// Adds a page with its own layouts, from the outside to the inside.
    /// The generated function `app()` uses it: a `_layout.rs` in a folder of
    /// `src/routes` wraps the pages of that folder.
    #[must_use]
    pub fn page<H, F, R>(mut self, path: &str, page: H, layouts: &[fn(View) -> View]) -> Self
    where
        H: Fn(PageRequest) -> F + Send + Sync + 'static,
        F: Future<Output = R> + Send + 'static,
        R: Into<PageResult>,
    {
        self.routes.push(Route {
            path: path.to_owned(),
            handler: handler(page),
            layouts: Some(layouts.to_vec()),
        });
        self
    }

    /// Sets the function that wraps each page of [`App::route`], usually with
    /// `<html>` and `<body>`.
    #[must_use]
    pub fn layout(mut self, layout: fn(View) -> View) -> Self {
        self.layout = Some(layout);
        self
    }

    /// Sets the name of the browser package: the files `<name>.js` and `<name>_bg.wasm`.
    #[must_use]
    pub fn package(mut self, name: &str) -> Self {
        self.package = Some(name.to_owned());
        self
    }

    /// Sets the folder that holds the browser package. The server serves it below `/_weave/`.
    #[must_use]
    pub fn package_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.package_dir = dir.into();
        self
    }

    /// Builds the axum router: one route for each page, `/_weave/` for the
    /// browser package, and a 404 page for every other path.
    pub fn into_router(self) -> Router {
        let shared = Arc::new(Shared {
            package: self.package,
        });
        let mut router = Router::new();
        for Route {
            path,
            handler,
            layouts,
        } in self.routes
        {
            let shared = Arc::clone(&shared);
            let layouts: Arc<[Layout]> = layouts
                .unwrap_or_else(|| self.layout.into_iter().collect())
                .into();
            let route = get(
                move |params: RawPathParams,
                      Query(query): Query<HashMap<String, String>>,
                      uri: Uri,
                      headers: HeaderMap| {
                    let request = PageRequest {
                        path: uri.path().to_owned(),
                        params: params
                            .iter()
                            .map(|(name, value)| (name.to_owned(), value.to_owned()))
                            .collect(),
                        query,
                        headers,
                    };
                    let page = handler(request);
                    let layouts = Arc::clone(&layouts);
                    async move { respond(page.await, &layouts, &shared) }
                },
            );
            router = router.route(&path, route);
        }
        router
            .merge(assets::router(self.package_dir))
            .fallback(|| async { not_found() })
    }
}

fn handler<H, F, R>(page: H) -> Handler
where
    H: Fn(PageRequest) -> F + Send + Sync + 'static,
    F: Future<Output = R> + Send + 'static,
    R: Into<PageResult>,
{
    Arc::new(move |request| {
        let future = page(request);
        Box::pin(async move { future.await.into() })
    })
}

/// `layouts` go from the outside to the inside, so the last one wraps first.
fn respond(result: PageResult, layouts: &[Layout], shared: &Shared) -> Response {
    match result {
        PageResult::View(view) => {
            let view = layouts.iter().rev().fold(view, |view, layout| layout(view));
            let rendered = weave_view::render(view);
            Html(document::page(rendered, shared.package.as_deref())).into_response()
        }
        PageResult::Redirect(location) => match HeaderValue::try_from(location) {
            Ok(location) => (StatusCode::SEE_OTHER, [(LOCATION, location)]).into_response(),
            Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
        },
        PageResult::NotFound => not_found(),
    }
}

fn not_found() -> Response {
    (StatusCode::NOT_FOUND, Html(document::NOT_FOUND)).into_response()
}
