//! The app: routes, layouts and the conversion to an axum router.

use std::collections::HashMap;
use std::future::Future;
use std::panic::AssertUnwindSafe;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::to_bytes;
use axum::extract::{Query, RawPathParams, Request};
use axum::http::header::{
    CACHE_CONTROL, CONTENT_SECURITY_POLICY, CONTENT_SECURITY_POLICY_REPORT_ONLY, CONTENT_TYPE,
    LOCATION, SET_COOKIE,
};
use axum::http::{Extensions, HeaderMap, HeaderName, HeaderValue, Method, StatusCode, Uri};
use axum::middleware::map_response;
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use futures_util::FutureExt;
use tokio::time::Instant;
use tower_http::compression::CompressionLayer;
use weave_view::{View, el};

use crate::assets;
use crate::base_path;
use crate::dev;
use crate::document::{self, Document};
use crate::metadata::Metadata;
use crate::page::{Outcome, PageRequest, PageResult};
use crate::redirect;
use crate::security::Security;
use crate::server_fn::{ServerFnError, ServerFnHandler, ServerFnRoute};
use crate::site::Site;

type PageFuture = Pin<Box<dyn Future<Output = PageResult> + Send>>;
type Handler = Arc<dyn Fn(PageRequest) -> PageFuture + Send + Sync>;
type Layout = fn(View) -> View;
type Middleware = Box<dyn FnOnce(Router) -> Router + Send + Sync>;

/// How long the page functions of a request may run, at the start.
const TIMEOUT: Duration = Duration::from_secs(30);

/// How many bytes of a form post the server reads, at the start.
const BODY_LIMIT: usize = 1024 * 1024;

/// One page. Without `layouts`, the page uses the layout of the app.
struct Route {
    path: String,
    handler: Handler,
    /// The function for the form posts of the page: see [`App::action`].
    action: Option<Handler>,
    layouts: Option<Vec<Layout>>,
}

/// The routes and settings of one app.
///
/// The generated function `app()` of an app crate builds it. Turn it into an
/// HTTP service with [`App::into_router`] or run it with [`crate::serve`].
pub struct App {
    routes: Vec<Route>,
    server_fns: Vec<ServerFnRoute>,
    layout: Option<Layout>,
    not_found: Option<Handler>,
    error: Option<Handler>,
    package: Option<String>,
    islands: bool,
    package_dir: PathBuf,
    public_dir: PathBuf,
    base_path: String,
    nest_base_path: bool,
    enhance_forms: bool,
    dev: Option<String>,
    extra: Option<Router>,
    compression: bool,
    site: Option<Site>,
    security: Security,
    timeout: Option<Duration>,
    state: Extensions,
    middleware: Vec<Middleware>,
    body_limit: usize,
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
    islands: bool,
    public_dir: PathBuf,
    base_path: String,
    enhance_forms: bool,
    dev: Option<String>,
    site: Option<Site>,
    security: Arc<Security>,
    timeout: Option<Duration>,
    state: Arc<Extensions>,
    body_limit: usize,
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
            server_fns: Vec::new(),
            layout: None,
            not_found: None,
            error: None,
            package: None,
            islands: false,
            package_dir: folder("WEAVE_PKG_DIR", "pkg"),
            public_dir: folder("WEAVE_PUBLIC_DIR", "public"),
            base_path: String::new(),
            nest_base_path: false,
            enhance_forms: true,
            dev: None,
            extra: None,
            compression: true,
            site: None,
            security: Security::new(),
            timeout: Some(TIMEOUT),
            state: Extensions::new(),
            middleware: Vec::new(),
            body_limit: BODY_LIMIT,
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
            action: None,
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
            action: None,
            layouts: Some(layouts.to_vec()),
        });
        self
    }

    /// Adds the function for the form posts of a page. The generated function
    /// `app()` calls it for a route file with `pub async fn action`. The
    /// path is the path of the page: the page and its action share one URL, so
    /// a form with `method="post"` and no `action` attribute posts to the page
    /// that shows it. The action uses the layouts of the page.
    ///
    /// Before the action runs, the server checks where the post comes from
    /// (see [`Security::no_origin_check`]), and it reads the body. The body
    /// must be `application/x-www-form-urlencoded`, and at most
    /// [`App::body_limit`] bytes. The action reads the fields with
    /// [`PageRequest::form`].
    ///
    /// An action answers like a page, with these differences:
    ///
    /// - [`PageResult::Redirect`] is always 303, so the browser loads the next
    ///   page with GET. [`PageResult::permanent`] does not apply.
    ///   Redirect after a successful post: a reload of the next page does not
    ///   post the form again.
    /// - A view has `cache-control: no-store` unless the action sets another
    ///   value. To show a form with errors, return the view with
    ///   `.status(422)`.
    /// - [`PageResult::NotFound`] shows the 404 page. A static file is not
    ///   sent for a post.
    ///
    /// The time limit of [`App::timeout`] also covers the reading of the body.
    /// A body that is too slow gives 408.
    ///
    /// # Panics
    ///
    /// When no page has this path. Call [`App::route`] or [`App::page`] first.
    #[must_use]
    pub fn action<H, F, R>(mut self, path: &str, action: H) -> Self
    where
        H: Fn(PageRequest) -> F + Send + Sync + 'static,
        F: Future<Output = R> + Send + 'static,
        R: Into<PageResult>,
    {
        let Some(route) = self.routes.iter_mut().find(|route| route.path == path) else {
            panic!("weave: App::action: there is no page with the path {path}");
        };
        route.action = Some(handler(action));
        self
    }

    /// Sets how many bytes of the body of a form post the server reads. It is
    /// 1 MiB at the start. A larger body gives status 413. The limit does not
    /// apply to the routes of [`App::merge`].
    #[must_use]
    pub fn body_limit(mut self, bytes: usize) -> Self {
        self.body_limit = bytes;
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

    /// Says that the browser package has islands. The code of `weave-build`
    /// calls it, so that an answer to an enhanced form can bring the first
    /// island to a page.
    #[doc(hidden)]
    #[must_use]
    pub fn with_islands(mut self) -> Self {
        self.islands = true;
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

    /// Stores a value that every page function can read with
    /// [`PageRequest::state`], also the 404 page and the error page. A second
    /// call with the same type replaces the first value.
    ///
    /// The server clones nothing: the value stays in one place, and a page
    /// reads it by reference. For data that changes, store a type with a lock,
    /// for example `Arc<Mutex<Vec<String>>>`, or a client of a database.
    #[must_use]
    pub fn state<T: Clone + Send + Sync + 'static>(mut self, value: T) -> Self {
        self.state.insert(value);
        self
    }

    /// Wraps the router of the app, for example with a layer of tower. The
    /// closure gets the router and gives it back:
    ///
    /// ```ignore
    /// app.middleware(|router| router.layer(my_layer))
    /// ```
    ///
    /// The wrapper covers the pages, the form actions, the routes of
    /// [`App::merge`], the static files, the 404 page and the answer 405. The
    /// compression, the security headers and `noindex` of the site wrap the
    /// middleware, so they also change what it answers.
    ///
    /// It runs after the routing, so it cannot change the path of a request.
    /// The time limit of [`App::timeout`] does not apply to it. A value that
    /// it puts into the extensions of the request is available through
    /// [`PageRequest::extension`]. Call it again to add a second wrapper: the
    /// later call is the outer one.
    #[must_use]
    pub fn middleware(
        mut self,
        wrap: impl FnOnce(Router) -> Router + Send + Sync + 'static,
    ) -> Self {
        self.middleware.push(Box::new(wrap));
        self
    }

    /// Sets the external URL prefix for an app behind a reverse proxy that
    /// strips the prefix before forwarding (for example GKE `HTTPRoute` with
    /// `ReplacePrefixMatch: /`).
    ///
    /// Normalizes `prefix` to `""` or `"/prefix"` without a trailing slash.
    /// Server routes remain mounted at `/`, while emitted browser asset paths,
    /// dev reload event stream URLs, server function URLs (via
    /// `<meta name="weave-base-path">`), [`PageRequest::href`], and
    /// [`PageResult::Redirect`] all include the prefix.
    #[must_use]
    pub fn base_path(mut self, prefix: &str) -> Self {
        self.base_path = base_path::normalize(prefix);
        self.nest_base_path = false;
        self
    }

    /// Sets the URL prefix like [`App::base_path`] AND nests the axum router
    /// under that prefix so the app serves routes directly at `prefix/...`
    /// without a reverse proxy (useful for local testing).
    #[must_use]
    pub fn base_path_nested(mut self, prefix: &str) -> Self {
        self.base_path = base_path::normalize(prefix);
        self.nest_base_path = true;
        self
    }

    /// Registers a `#[server]` function route on the app.
    ///
    /// The generated `app()` function registers discovered `#[server]`
    /// functions automatically so they run inside [`App::middleware`] and
    /// [`Security`] layers.
    #[must_use]
    pub fn server_fn(mut self, route: ServerFnRoute) -> Self {
        self.server_fns.push(route);
        self
    }

    /// Turns progressive enhancement for `<form method="post">` elements on or
    /// off. It is on by default: when a page contains a standard POST form,
    /// weave emits a small inline script (automatically hashed in CSP) that
    /// submits the form via `fetch` without a full page reload when JavaScript
    /// is enabled, while standard HTML submission continues to work with
    /// JavaScript disabled.
    #[must_use]
    pub fn enhance_forms(mut self, on: bool) -> Self {
        self.enhance_forms = on;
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
            site.router(pages, self.timeout, &self.base_path)
        });
        let security = Arc::new(self.security);
        let shared = Arc::new(Shared {
            layout: self.layout,
            not_found: self.not_found,
            error: self.error,
            package: self.package,
            islands: self.islands,
            public_dir: self.public_dir,
            base_path: self.base_path.clone(),
            enhance_forms: self.enhance_forms,
            dev: self.dev.clone(),
            site: self.site,
            security: Arc::clone(&security),
            timeout: self.timeout,
            state: Arc::new(self.state),
            body_limit: self.body_limit,
        });
        let mut router = Router::new();
        if let Some(build) = self.dev {
            router = router.route(dev::EVENTS, get(move || async move { dev::events(&build) }));
        }
        for ServerFnRoute { path, handler } in self.server_fns {
            let shared = Arc::clone(&shared);
            router = router.route(
                path,
                post(
                    move |Query(query): Query<HashMap<String, String>>,
                          uri: Uri,
                          headers: HeaderMap,
                          request: Request| {
                        let (handler, shared) = (Arc::clone(&handler), Arc::clone(&shared));
                        async move {
                            respond_server_fn(&handler, &shared, &uri, query, headers, request)
                                .await
                        }
                    },
                ),
            );
        }
        for Route {
            path,
            handler,
            action,
            layouts,
        } in self.routes
        {
            let layouts: Arc<[Layout]> = layouts
                .unwrap_or_else(|| self.layout.into_iter().collect())
                .into();
            let mut route = get({
                let (handler, layouts, shared) =
                    (handler, Arc::clone(&layouts), Arc::clone(&shared));
                move |params: RawPathParams,
                      Query(query): Query<HashMap<String, String>>,
                      uri: Uri,
                      headers: HeaderMap,
                      request: Request| {
                    let request = page_request(
                        &uri,
                        params_of(&params),
                        query,
                        headers,
                        &shared,
                        request.into_parts().0.extensions,
                        Vec::new(),
                    );
                    let (handler, layouts, shared) = (
                        Arc::clone(&handler),
                        Arc::clone(&layouts),
                        Arc::clone(&shared),
                    );
                    async move {
                        let deadline = deadline(shared.timeout);
                        respond(&handler, request, &layouts, &shared, deadline, false).await
                    }
                }
            });
            if let Some(action) = action {
                let (layouts, shared) = (Arc::clone(&layouts), Arc::clone(&shared));
                route = route.post(
                    move |params: RawPathParams,
                          Query(query): Query<HashMap<String, String>>,
                          uri: Uri,
                          headers: HeaderMap,
                          request: Request| {
                        let params = params_of(&params);
                        let (action, layouts, shared) = (
                            Arc::clone(&action),
                            Arc::clone(&layouts),
                            Arc::clone(&shared),
                        );
                        async move {
                            let deadline = deadline(shared.timeout);
                            let (extensions, form) =
                                match accept(&shared, &uri, &headers, request, deadline).await {
                                    Ok(post) => post,
                                    Err(refusal) => return *refusal,
                                };
                            let request = page_request(
                                &uri, params, query, headers, &shared, extensions, form,
                            );
                            respond(&action, request, &layouts, &shared, deadline, true).await
                        }
                    },
                );
            }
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
                  headers: HeaderMap,
                  request: Request| {
                let shared = Arc::clone(&shared);
                async move {
                    if (method == Method::GET || method == Method::HEAD)
                        && let Some(file) =
                            assets::public_file(&shared.public_dir, uri.path(), &headers).await
                    {
                        return file;
                    }
                    let request = page_request(
                        &uri,
                        HashMap::new(),
                        query,
                        headers,
                        &shared,
                        request.into_parts().0.extensions,
                        Vec::new(),
                    );
                    not_found(request, &shared, deadline(shared.timeout)).await
                }
            },
        );
        for wrap in self.middleware {
            router = wrap(router);
        }
        if self.nest_base_path && !self.base_path.is_empty() {
            router = Router::new().nest_service(&self.base_path, router);
        }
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

/// The request that a page function gets.
fn page_request(
    uri: &Uri,
    params: HashMap<String, String>,
    query: HashMap<String, String>,
    headers: HeaderMap,
    shared: &Shared,
    extensions: Extensions,
    form: Vec<(String, String)>,
) -> PageRequest {
    PageRequest {
        path: uri.path().to_owned(),
        base_path: shared.base_path.clone(),
        params,
        query,
        headers,
        state: Arc::clone(&shared.state),
        extensions: Arc::new(extensions),
        form: Arc::new(form),
    }
}

fn params_of(params: &RawPathParams) -> HashMap<String, String> {
    params
        .iter()
        .map(|(name, value)| (name.to_owned(), value.to_owned()))
        .collect()
}

/// A plain answer for a post that the server does not pass to the action.
fn refuse(status: StatusCode, text: &'static str) -> Box<Response> {
    Box::new((status, text).into_response())
}

/// Whether the error of the body reader is the size limit. The limit is a
/// cause of the error, not the error itself.
fn too_large(error: &axum::Error) -> bool {
    let mut source: Option<&(dyn std::error::Error + 'static)> = Some(error);
    while let Some(error) = source {
        if error.is::<http_body_util::LengthLimitError>() {
            return true;
        }
        source = error.source();
    }
    false
}

/// Whether the `content-type` is a form: the type, without its parameters.
fn is_form(headers: &HeaderMap) -> bool {
    headers
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .is_some_and(|kind| {
            kind.trim()
                .eq_ignore_ascii_case("application/x-www-form-urlencoded")
        })
}

/// Whether the `content-type` is JSON: the type, without its parameters.
fn is_json(headers: &HeaderMap) -> bool {
    headers
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .is_some_and(|kind| kind.trim().eq_ignore_ascii_case("application/json"))
}

fn json_error(error: ServerFnError) -> Response {
    let status = StatusCode::from_u16(error.status()).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    let body = serde_json::to_vec(&error)
        .unwrap_or_else(|_| b"{\"status\":500,\"message\":\"internal server error\"}".to_vec());
    (
        status,
        [
            (CONTENT_TYPE, HeaderValue::from_static("application/json")),
            (CACHE_CONTROL, HeaderValue::from_static("no-store")),
        ],
        body,
    )
        .into_response()
}

/// Handles a `POST /_weave/fn/<name>` server function invocation.
async fn respond_server_fn(
    handler: &ServerFnHandler,
    shared: &Shared,
    uri: &Uri,
    query: HashMap<String, String>,
    headers: HeaderMap,
    request: Request,
) -> Response {
    let deadline = deadline(shared.timeout);
    let site = shared.site.as_ref().map(Site::origin);
    if let Err(reason) = shared.security.check_origin(&headers, uri, site) {
        eprintln!(
            "weave: {}: the server function call is refused: {reason}",
            uri.path()
        );
        return json_error(ServerFnError::forbidden(
            "this request does not come from this site",
        ));
    }
    if !is_json(&headers) {
        return json_error(ServerFnError::with_status(
            415,
            "the body must be application/json",
        ));
    }
    let (parts, body) = request.into_parts();
    let read = to_bytes(body, shared.body_limit);
    let bytes = match deadline {
        Some(deadline) => match tokio::time::timeout_at(deadline, read).await {
            Ok(result) => result,
            Err(_) => {
                return json_error(ServerFnError::with_status(408, "the body came too slowly"));
            }
        },
        None => read.await,
    };
    let bytes = match bytes {
        Ok(bytes) => bytes,
        Err(error) => {
            return if too_large(&error) {
                json_error(ServerFnError::with_status(413, "the body is too large"))
            } else {
                json_error(ServerFnError::bad_request("the body cannot be read"))
            };
        }
    };
    let page_req = page_request(
        uri,
        HashMap::new(),
        query,
        headers,
        shared,
        parts.extensions,
        Vec::new(),
    );
    let fut =
        AssertUnwindSafe(async move { handler(page_req, bytes.to_vec()).await }).catch_unwind();
    let done = match deadline {
        Some(deadline) => tokio::time::timeout_at(deadline, fut).await,
        None => Ok(fut.await),
    };
    match done {
        Ok(Ok(Ok(payload))) => (
            StatusCode::OK,
            [
                (CONTENT_TYPE, HeaderValue::from_static("application/json")),
                (CACHE_CONTROL, HeaderValue::from_static("no-store")),
            ],
            payload,
        )
            .into_response(),
        Ok(Ok(Err(error))) => json_error(error),
        Ok(Err(_)) => {
            eprintln!("weave: {}: the server function panicked", uri.path());
            json_error(ServerFnError::new("internal server error"))
        }
        Err(_) => {
            eprintln!(
                "weave: {}: the server function did not finish in time",
                uri.path()
            );
            json_error(ServerFnError::new(
                "the server function did not finish in time",
            ))
        }
    }
}

/// Checks a form post and reads its body, before the action runs. The error
/// is the answer to send.
async fn accept(
    shared: &Shared,
    uri: &Uri,
    headers: &HeaderMap,
    request: Request,
    deadline: Option<Instant>,
) -> Result<(Extensions, Vec<(String, String)>), Box<Response>> {
    let site = shared.site.as_ref().map(Site::origin);
    if let Err(reason) = shared.security.check_origin(headers, uri, site) {
        eprintln!("weave: {}: the post is refused: {reason}", uri.path());
        return Err(refuse(
            StatusCode::FORBIDDEN,
            "403: this post does not come from this site\n",
        ));
    }
    if !is_form(headers) {
        return Err(refuse(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "415: the body must be application/x-www-form-urlencoded\n",
        ));
    }
    let (parts, body) = request.into_parts();
    let read = to_bytes(body, shared.body_limit);
    let bytes = match deadline {
        Some(deadline) => tokio::time::timeout_at(deadline, read).await.map_err(|_| {
            refuse(
                StatusCode::REQUEST_TIMEOUT,
                "408: the body came too slowly\n",
            )
        })?,
        None => read.await,
    };
    let bytes = bytes.map_err(|error| {
        if too_large(&error) {
            refuse(
                StatusCode::PAYLOAD_TOO_LARGE,
                "413: the body is too large\n",
            )
        } else {
            refuse(StatusCode::BAD_REQUEST, "400: the body cannot be read\n")
        }
    })?;
    let form = form_urlencoded::parse(&bytes).into_owned().collect();
    Ok((parts.extensions, form))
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
    if !shared.base_path.is_empty() {
        head.push(
            el("meta")
                .attr("name", "weave-base-path")
                .attr("content", shared.base_path.clone())
                .into(),
        );
    }
    if let Some(meta) = meta {
        head.extend(meta.head(shared.site.as_ref(), &shared.base_path, path));
    }
    head.extend(page);
    let rendered = weave_view::render_with_head(view, head);
    if meta.is_some() && !rendered.html.contains("</head>") {
        eprintln!("weave: {path}: the document has no <head>, so the metadata is not written");
    }
    document::page(
        rendered,
        shared.package.as_deref(),
        shared.dev.as_deref(),
        &shared.base_path,
        shared.enhance_forms,
        shared.islands,
    )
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

/// `action` is true for the answer to a form post: see [`App::action`].
async fn respond(
    handler: &Handler,
    request: PageRequest,
    layouts: &[Layout],
    shared: &Shared,
    deadline: Option<Instant>,
    action: bool,
) -> Response {
    let again = request.clone();
    let (outcome, headers, meta) = run(handler, request, deadline).await.into_parts();
    match outcome {
        Outcome::View(view, status) => {
            let page = html(view, layouts, meta.as_deref(), &again.path, shared);
            let status = status.unwrap_or(StatusCode::OK);
            let mut response = answer(status, page, &headers, shared);
            if action {
                // The answer to a post is for one user at one time.
                response
                    .headers_mut()
                    .entry(CACHE_CONTROL)
                    .or_insert(HeaderValue::from_static("no-store"));
            }
            response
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
            // A browser sends the post again after 308, so an action never gives it.
            match redirect::response(&target, external, permanent && !action, &shared.base_path) {
                Ok(response) => with(response, &headers),
                Err(error) => failed(again, &error, shared, deadline).await,
            }
        }
        // A route with a parameter at the root, for example `/{city}`, also
        // matches `/style.css`. When its page has nothing for that name, the
        // static file gets its turn before the 404 page.
        Outcome::NotFound => {
            if !action
                && let Some(file) =
                    assets::public_file(&shared.public_dir, &again.path, &again.headers).await
            {
                return file;
            }
            with(not_found(again, shared, deadline).await, &headers)
        }
        Outcome::Error(error) => failed(again, &error, shared, deadline).await,
    }
}

/// Sets the headers of a page on its response. A header of the page replaces
/// a header of the same name that the response has. The exception is
/// `set-cookie`: the cookies of the page come after the cookies that the
/// response has, for example from the 404 page.
fn with(mut response: Response, headers: &HeaderMap) -> Response {
    for name in headers.keys().filter(|name| **name != SET_COOKIE) {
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
        Outcome::View(view, _) => view,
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
            let page = document::plain(
                document::NOT_FOUND,
                shared.dev.as_deref(),
                &shared.base_path,
            );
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
            let page = document::plain(document::ERROR, shared.dev.as_deref(), &shared.base_path);
            answer(status, page, &HeaderMap::new(), shared)
        }
    }
}
