//! The app: routes, layouts and the conversion to an axum router.

use std::collections::HashMap;
use std::future::Future;
use std::panic::AssertUnwindSafe;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::extract::{Query, RawPathParams};
use axum::http::header::{CONTENT_SECURITY_POLICY, CONTENT_SECURITY_POLICY_REPORT_ONLY, LOCATION};
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, Uri};
use axum::middleware::map_response;
use axum::response::{Html, IntoResponse, Response};
use axum::routing::get;
use futures_util::FutureExt;
use tokio::time::Instant;
use tower_http::compression::CompressionLayer;
use weave_view::View;

use crate::assets;
use crate::dev;
use crate::document::{self, Document};
use crate::metadata::Metadata;
use crate::page::{Outcome, PageRequest, PageResult};
use crate::redirect;
use crate::security::Security;
use crate::site::Site;

type PageFuture = Pin<Box<dyn Future<Output = PageResult> + Send>>;
type Handler = Arc<dyn Fn(PageRequest) -> PageFuture + Send + Sync>;
type Layout = fn(View) -> View;

/// How long the page functions of a request may run, at the start.
const TIMEOUT: Duration = Duration::from_secs(30);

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
    not_found: Option<Handler>,
    error: Option<Handler>,
    package: Option<String>,
    package_dir: PathBuf,
    public_dir: PathBuf,
    dev: Option<String>,
    extra: Option<Router>,
    compression: bool,
    site: Option<Site>,
    security: Security,
    timeout: Option<Duration>,
}

impl Default for App {
    fn default() -> Self {
        Self::new()
    }
}

/// What every request needs.
struct Shared {
    layout: Option<Layout>,
    not_found: Option<Handler>,
    error: Option<Handler>,
    package: Option<String>,
    public_dir: PathBuf,
    dev: Option<String>,
    site: Option<Site>,
    security: Arc<Security>,
    timeout: Option<Duration>,
}

fn folder(variable: &str, default: &str) -> PathBuf {
    std::env::var_os(variable).map_or_else(|| default.into(), Into::into)
}

impl App {
    /// An app without routes. The package folder comes from `WEAVE_PKG_DIR`,
    /// or is `pkg`. The folder of the static files comes from
    /// `WEAVE_PUBLIC_DIR`, or is `public`.
    pub fn new() -> Self {
        Self {
            routes: Vec::new(),
            layout: None,
            not_found: None,
            error: None,
            package: None,
            package_dir: folder("WEAVE_PKG_DIR", "pkg"),
            public_dir: folder("WEAVE_PUBLIC_DIR", "public"),
            dev: None,
            extra: None,
            compression: true,
            site: None,
            security: Security::new(),
            timeout: Some(TIMEOUT),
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

    /// Sets the function that wraps each page of [`App::route`], the 404 page
    /// and the error page, usually with `<html>` and `<body>`.
    #[must_use]
    pub fn layout(mut self, layout: fn(View) -> View) -> Self {
        self.layout = Some(layout);
        self
    }

    /// Sets the page for a path that has no page and no static file, and for
    /// [`PageResult::NotFound`]. The status is 404.
    #[must_use]
    pub fn not_found<H, F, R>(mut self, page: H) -> Self
    where
        H: Fn(PageRequest) -> F + Send + Sync + 'static,
        F: Future<Output = R> + Send + 'static,
        R: Into<PageResult>,
    {
        self.not_found = Some(handler(page));
        self
    }

    /// Sets the page for [`PageResult::Error`] and for a page function that
    /// panics. The status is 500. The page does not receive the error: the
    /// server writes it to the standard error stream.
    #[must_use]
    pub fn error<H, F, R>(mut self, page: H) -> Self
    where
        H: Fn(PageRequest) -> F + Send + Sync + 'static,
        F: Future<Output = R> + Send + 'static,
        R: Into<PageResult>,
    {
        self.error = Some(handler(page));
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

    /// Sets the folder that holds the static files of the app. The server
    /// serves `<dir>/style.css` as `/style.css`. A page has priority over a
    /// file. When the page answers [`PageResult::NotFound`], the file is used.
    #[must_use]
    pub fn public_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.public_dir = dir.into();
        self
    }

    /// Adds axum routes of the app, for example an API. A page with the same
    /// path and method is an error: axum panics in [`App::into_router`]. So is
    /// a route for `/sitemap.xml` or `/robots.txt` when [`Site`] serves that
    /// file. The compression of [`App::compression`] also
    /// applies to these routes. It does not apply to a route that you add to
    /// the router after [`App::into_router`].
    #[must_use]
    pub fn merge(mut self, router: Router) -> Self {
        self.extra = Some(match self.extra {
            Some(extra) => extra.merge(router),
            None => router,
        });
        self
    }

    /// Turns the compression of responses on or off. It is on at the start.
    ///
    /// When the request accepts it, the server compresses a response with
    /// Brotli or gzip and sends `vary: accept-encoding`. This applies to
    /// pages, static files, the browser package and the routes of
    /// [`App::merge`]. The server does not compress an image (SVG is
    /// compressed), an event stream, a response below 32 bytes, or a response
    /// that already has `content-encoding`. Turn it off when a proxy in front
    /// of the server compresses.
    #[must_use]
    pub fn compression(mut self, on: bool) -> Self {
        self.compression = on;
        self
    }

    /// Sets the public URL of the site and what search engines see: see
    /// [`Site`].
    #[must_use]
    pub fn site(mut self, site: Site) -> Self {
        self.site = Some(site);
        self
    }

    /// Sets the security headers: see [`Security`]. Without this call, the app
    /// has [`Security::new`].
    #[must_use]
    pub fn security(mut self, security: Security) -> Self {
        self.security = security;
        self
    }

    /// Sets how long a request may wait for the page functions. It is 30
    /// seconds at the start, and `None` removes the limit. A page that takes
    /// longer gives status 500. The error page or the 404 page of the request
    /// has only the time that is left.
    ///
    /// The functions of [`crate::Sitemap::entries`] have this limit together.
    /// It does not apply to the routes of [`App::merge`]. It can stop a
    /// function only at an `.await`, so it cannot stop code that blocks the
    /// thread.
    #[must_use]
    pub fn timeout(mut self, limit: impl Into<Option<Duration>>) -> Self {
        self.timeout = limit.into();
        self
    }

    /// Turns on the development mode. Every page gets a small script. The
    /// script loads the page again when the server starts again with another
    /// `build`. `weave dev` sets `WEAVE_DEV_BUILD`, and [`crate::serve`] reads
    /// it and calls this function. Do not use it in production.
    #[must_use]
    pub fn dev(mut self, build: &str) -> Self {
        self.dev = Some(dev::build_id(build));
        self
    }

    /// Builds the axum router: one route for each page, the routes of
    /// [`App::merge`], `/sitemap.xml` and `/robots.txt` of [`App::site`],
    /// `/_weave/` for the browser package, then the static files, then the 404
    /// page. The compression and the security headers wrap all of them.
    pub fn into_router(self) -> Router {
        let hidden = self.site.as_ref().is_some_and(|site| !site.indexable);
        let files = self.site.as_ref().map(|site| {
            let pages = self.routes.iter().map(|route| &route.path);
            let pages = pages.filter(|path| !path.contains('{')).cloned().collect();
            site.router(pages, self.timeout)
        });
        let security = Arc::new(self.security);
        let shared = Arc::new(Shared {
            layout: self.layout,
            not_found: self.not_found,
            error: self.error,
            package: self.package,
            public_dir: self.public_dir,
            dev: self.dev.clone(),
            site: self.site,
            security: Arc::clone(&security),
            timeout: self.timeout,
        });
        let mut router = Router::new();
        if let Some(build) = self.dev {
            router = router.route(dev::EVENTS, get(move || async move { dev::events(&build) }));
        }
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
                    let handler = Arc::clone(&handler);
                    let layouts = Arc::clone(&layouts);
                    let shared = Arc::clone(&shared);
                    async move {
                        let deadline = deadline(shared.timeout);
                        respond(&handler, request, &layouts, &shared, deadline).await
                    }
                },
            );
            router = router.route(&path, route);
        }
        if let Some(extra) = self.extra {
            router = router.merge(extra);
        }
        if let Some(files) = files {
            router = router.merge(files);
        }
        let mut router = router.merge(assets::router(self.package_dir)).fallback(
            move |method: Method,
                  Query(query): Query<HashMap<String, String>>,
                  uri: Uri,
                  headers: HeaderMap| {
                let shared = Arc::clone(&shared);
                async move {
                    if (method == Method::GET || method == Method::HEAD)
                        && let Some(file) =
                            assets::public_file(&shared.public_dir, uri.path(), &headers).await
                    {
                        return file;
                    }
                    let request = PageRequest {
                        path: uri.path().to_owned(),
                        params: HashMap::new(),
                        query,
                        headers,
                    };
                    not_found(request, &shared, deadline(shared.timeout)).await
                }
            },
        );
        if hidden {
            router = router.layer(map_response(noindex));
        }
        router = router.layer(map_response(move |mut response: Response| {
            let security = Arc::clone(&security);
            async move {
                security.apply(response.headers_mut());
                response
            }
        }));
        if self.compression {
            router.layer(CompressionLayer::new())
        } else {
            router
        }
    }
}

/// For a site that is not indexable: see [`Site::indexable`].
async fn noindex(mut response: Response) -> Response {
    response.headers_mut().insert(
        HeaderName::from_static("x-robots-tag"),
        HeaderValue::from_static("noindex, nofollow"),
    );
    response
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

/// When the page functions of a request must be done. `None` is no limit.
fn deadline(limit: Option<Duration>) -> Option<Instant> {
    limit.and_then(|limit| Instant::now().checked_add(limit))
}

/// Runs a page function. A panic or a function that does not finish in time
/// becomes [`PageResult::Error`], so one bad page does not close or hold the
/// connection without an answer.
///
/// A function that is ready at once still gives its result after the deadline,
/// so the error page of a page that was too slow can still be written.
async fn run(handler: &Handler, request: PageRequest, deadline: Option<Instant>) -> PageResult {
    let path = request.path.clone();
    let page = AssertUnwindSafe(async move { handler(request).await }).catch_unwind();
    let done = match deadline {
        Some(deadline) => tokio::time::timeout_at(deadline, page).await,
        None => Ok(page.await),
    };
    match done {
        Ok(Ok(result)) => result,
        Ok(Err(_)) => PageResult::Error(format!("the page function for {path} panicked")),
        Err(_) => PageResult::Error(format!(
            "the page function for {path} did not finish in time"
        )),
    }
}

/// `layouts` go from the outside to the inside, so the last one wraps first.
///
/// The `Head` items are taken after each step, so their order does not depend
/// on the place of `Head` in a layout: the outer layout is first, then the
/// metadata and then the page. The last item of a kind wins, so the metadata
/// wins over the layouts, and a `Head` of the page wins over the metadata.
fn html(
    mut view: View,
    layouts: &[Layout],
    meta: Option<&Metadata>,
    path: &str,
    shared: &Shared,
) -> Document {
    let page = weave_view::take_head(&mut view);
    let mut steps = Vec::with_capacity(layouts.len());
    for layout in layouts.iter().rev() {
        view = layout(view);
        steps.push(weave_view::take_head(&mut view));
    }
    let mut head: Vec<View> = steps.into_iter().rev().flatten().collect();
    if let Some(meta) = meta {
        head.extend(meta.head(shared.site.as_ref(), path));
    }
    head.extend(page);
    let rendered = weave_view::render_with_head(view, head);
    if meta.is_some() && !rendered.html.contains("</head>") {
        eprintln!("weave: {path}: the document has no <head>, so the metadata is not written");
    }
    document::page(rendered, shared.package.as_deref(), shared.dev.as_deref())
}

/// The response for a document: its content security policy, then the headers
/// of the page. A page that sets a policy header gets no policy of weave.
fn answer(
    status: StatusCode,
    document: Document,
    headers: &HeaderMap,
    shared: &Shared,
) -> Response {
    let own = headers.contains_key(CONTENT_SECURITY_POLICY)
        || headers.contains_key(CONTENT_SECURITY_POLICY_REPORT_ONLY);
    let policy = if own {
        None
    } else {
        shared.security.policy(&document)
    };
    let mut response = (status, Html(document.html)).into_response();
    if let Some((name, value)) = policy {
        response.headers_mut().insert(name, value);
    }
    with(response, headers)
}

async fn respond(
    handler: &Handler,
    request: PageRequest,
    layouts: &[Layout],
    shared: &Shared,
    deadline: Option<Instant>,
) -> Response {
    let again = request.clone();
    let (outcome, headers, meta) = run(handler, request, deadline).await.into_parts();
    match outcome {
        Outcome::View(view) => {
            let page = html(view, layouts, meta.as_deref(), &again.path, shared);
            answer(StatusCode::OK, page, &headers, shared)
        }
        Outcome::Redirect {
            target,
            external,
            permanent,
        } => {
            // A `location` header of the page would replace the checked target.
            if headers.contains_key(LOCATION) {
                let error = "a redirect cannot also set the `location` header";
                return failed(again, error, shared, deadline).await;
            }
            match redirect::response(&target, external, permanent) {
                Ok(response) => with(response, &headers),
                Err(error) => failed(again, &error, shared, deadline).await,
            }
        }
        // A route with a parameter at the root, for example `/{city}`, also
        // matches `/style.css`. When its page has nothing for that name, the
        // static file gets its turn before the 404 page.
        Outcome::NotFound => {
            match assets::public_file(&shared.public_dir, &again.path, &again.headers).await {
                Some(file) => file,
                None => with(not_found(again, shared, deadline).await, &headers),
            }
        }
        Outcome::Error(error) => failed(again, &error, shared, deadline).await,
    }
}

/// Sets the headers of a page on its response. A header of the page replaces
/// a header of the same name that the response has.
fn with(mut response: Response, headers: &HeaderMap) -> Response {
    for name in headers.keys() {
        response.headers_mut().remove(name);
    }
    for (name, value) in headers {
        response.headers_mut().append(name, value.clone());
    }
    response
}

/// The page of the app for a status, inside the layout of the app. Only a
/// view counts: a redirect or an error from this page gives `None`. The
/// response has the headers of this page.
async fn special(
    handler: Option<&Handler>,
    request: PageRequest,
    status: StatusCode,
    shared: &Shared,
    deadline: Option<Instant>,
) -> Option<Response> {
    let path = request.path.clone();
    let (outcome, headers, meta) = run(handler?, request, deadline).await.into_parts();
    let view = match outcome {
        Outcome::View(view) => view,
        Outcome::Error(error) => {
            eprintln!("weave: {path}: {error}");
            return None;
        }
        _ => return None,
    };
    let layouts: Vec<Layout> = shared.layout.into_iter().collect();
    let page = html(view, &layouts, meta.as_deref(), &path, shared);
    Some(answer(status, page, &headers, shared))
}

async fn not_found(request: PageRequest, shared: &Shared, deadline: Option<Instant>) -> Response {
    let status = StatusCode::NOT_FOUND;
    let page = shared.not_found.as_ref();
    match special(page, request, status, shared, deadline).await {
        Some(page) => page,
        None => {
            let page = document::plain(document::NOT_FOUND, shared.dev.as_deref());
            answer(status, page, &HeaderMap::new(), shared)
        }
    }
}

/// The browser gets the error page, not the message. The message can hold
/// details of the server, so it goes only to the standard error stream.
async fn failed(
    request: PageRequest,
    error: &str,
    shared: &Shared,
    deadline: Option<Instant>,
) -> Response {
    eprintln!("weave: {}: {error}", request.path);
    let status = StatusCode::INTERNAL_SERVER_ERROR;
    let page = shared.error.as_ref();
    match special(page, request, status, shared, deadline).await {
        Some(page) => page,
        None => {
            let page = document::plain(document::ERROR, shared.dev.as_deref());
            answer(status, page, &HeaderMap::new(), shared)
        }
    }
}
