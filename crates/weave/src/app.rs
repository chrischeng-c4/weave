//! Configure the application, its routes and shared request state.

mod api;
mod drain;
mod export;
mod foreign;
mod multipart;
mod request;
mod response;
mod router;
mod stream;

pub use export::ExportError;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::http::Extensions;
use tokio::time::Instant;
use weave_view::View;

use crate::asset_url::Assets;
use crate::frame::Reported;
use crate::layout::{IntoLayout, Layout};
use crate::page::{PageRequest, PageResult};
use crate::security::Security;
use crate::server_fn::ServerFnRoute;
use crate::session::Sessions;
use crate::site::Site;
use crate::static_site::StaticSite;
use crate::version::Version;
use crate::web_app::{Checked, WebApp};
use crate::{base_path, dev};

type PageFuture = Pin<Box<dyn Future<Output = PageResult> + Send>>;
type Handler = Arc<dyn Fn(PageRequest) -> PageFuture + Send + Sync>;
type Middleware = Box<dyn FnOnce(Router) -> Router + Send + Sync>;

/// How long the page functions of a request may run, at the start.
const TIMEOUT: Duration = Duration::from_secs(30);

/// How many bytes of a form post the server reads, at the start.
const BODY_LIMIT: usize = 1024 * 1024;

/// How many parts of a multipart form the server takes, at the start.
const PART_LIMIT: usize = 1000;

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
    streaming: bool,
    dev: Option<String>,
    api: Option<Router>,
    extra: Option<Router>,
    compression: bool,
    site: Option<Site>,
    security: Security,
    timeout: Option<Duration>,
    state: Extensions,
    middleware: Vec<Middleware>,
    body_limit: usize,
    file_limit: Option<usize>,
    part_limit: usize,
    sessions: Option<Sessions>,
    static_site: StaticSite,
    web_app: Option<WebApp>,
    version: Option<Version>,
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
    /// `<hash>/` when the package is in a hash folder, else empty.
    package_folder: String,
    islands: bool,
    public_dir: PathBuf,
    /// The hashes of the files of `public_dir`: see `asset`.
    assets: Arc<Assets>,
    base_path: String,
    enhance_forms: bool,
    streaming: bool,
    dev: Option<String>,
    site: Option<Site>,
    security: Arc<Security>,
    timeout: Option<Duration>,
    state: Arc<Extensions>,
    body_limit: usize,
    file_limit: Option<usize>,
    part_limit: usize,
    sessions: Option<Sessions>,
    /// Whether the files of `public_dir` are served. A static export copies them.
    public_files: bool,
    web_app: Option<Arc<Checked>>,
    /// The text of [`App::version`].
    version: Option<String>,
    /// The routes whose page has no frame (ADR 0031).
    unframed: Reported,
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
            streaming: true,
            dev: None,
            api: None,
            extra: None,
            compression: true,
            site: None,
            security: Security::new(),
            timeout: Some(TIMEOUT),
            state: Extensions::new(),
            middleware: Vec::new(),
            body_limit: BODY_LIMIT,
            file_limit: None,
            part_limit: PART_LIMIT,
            sessions: None,
            static_site: StaticSite::new(),
            web_app: None,
            version: None,
        }
    }

    /// Adds a page. `path` uses the axum syntax, for example `/blog/{slug}`.
    /// The page uses the layout that [`App::layout`] or [`App::layout_with`] sets.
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
    /// For layouts that can also take `&PageRequest`, use [`App::page_with`].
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
            layouts: Some(
                layouts
                    .iter()
                    .copied()
                    .map(IntoLayout::into_layout)
                    .collect(),
            ),
        });
        self
    }

    /// Adds a page with its own layouts, from the outside to the inside.
    /// Each entry is a [`Layout`] built from either `fn(View) -> View` or
    /// `fn(View, &PageRequest) -> View` (ADR 0040). The generated function
    /// `app()` calls it.
    #[must_use]
    pub fn page_with<H, F, R>(mut self, path: &str, page: H, layouts: &[Layout]) -> Self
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
    /// must be `application/x-www-form-urlencoded` or `multipart/form-data`,
    /// and at most [`App::body_limit`] bytes. The action reads the fields with
    /// [`PageRequest::form`] and the files with [`PageRequest::file`]. A
    /// multipart body also has the limits of [`App::file_limit`] and
    /// [`App::part_limit`].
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

    /// Sets how many bytes one file of a `multipart/form-data` post can have.
    /// A larger file gives status 413. There is no such limit at the start;
    /// [`App::body_limit`] still applies.
    #[must_use]
    pub fn file_limit(mut self, bytes: usize) -> Self {
        self.file_limit = Some(bytes);
        self
    }

    /// Sets how many parts a `multipart/form-data` post can have. Each file and
    /// each text field is a part, and so is an empty file input. It is 1000 at
    /// the start. More parts give status 413.
    #[must_use]
    pub fn part_limit(mut self, parts: usize) -> Self {
        self.part_limit = parts;
        self
    }

    /// Sets how many bytes of the body of a form post the server reads. It is
    /// 1 MiB at the start. A larger body gives status 413. It is also the
    /// `DefaultBodyLimit` of the routes of [`App::api`]. The limit does not
    /// apply to the routes of [`App::merge`].
    ///
    /// Before the 413, the server reads and throws away the rest of the body,
    /// at most 20 times the limit plus 64 KiB and until [`App::timeout`], so
    /// that a browser that still sends gets the answer. When the declared
    /// length has more left than that, the server reads none of it and
    /// answers at once. Some browsers then show a network error.
    ///
    /// The body is read into memory. Measured for bodies of 1 MiB to 64 MiB,
    /// a request used up to 3.4 times the size of the body while it was read
    /// and up to 1.9 times while the action ran. A urlencoded body with raw
    /// bytes that are not UTF-8 used up to 7 and 4.7 times. Weave does not
    /// limit the requests at a time. For large files, also
    /// see [`App::timeout`]; the form script gives up after 60 seconds, so add
    /// `data-weave-reload` to a form whose upload can take longer.
    #[must_use]
    pub fn body_limit(mut self, bytes: usize) -> Self {
        self.body_limit = bytes;
        self
    }

    /// Sets the function that wraps each page of [`App::route`], the 404 page
    /// and the error page, usually with `<html>` and `<body>`.
    #[must_use]
    pub fn layout(mut self, layout: fn(View) -> View) -> Self {
        self.layout = Some(layout.into_layout());
        self
    }

    /// Sets the layout that wraps each page of [`App::route`], the 404 page
    /// and the error page. Accepts either `fn(View) -> View` or
    /// `fn(View, &PageRequest) -> View` through [`IntoLayout`] (ADR 0040).
    /// The generated function `app()` calls it.
    #[must_use]
    pub fn layout_with<M>(mut self, layout: impl IntoLayout<M>) -> Self {
        self.layout = Some(layout.into_layout());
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
    ///
    /// When the folder has the manifest of `weave build`, the pages load the
    /// package from the hash folder that it names, and browsers may keep those
    /// files for a year. [`App::into_router`] reads the manifest one time.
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

    /// Adds the routes of a small backend, with the rules of Weave around them.
    /// The paths of the router are complete and start with `/api/`. The guide
    /// `docs/operations/small-backend.md` says when an app needs a backend of
    /// its own.
    ///
    /// ```
    /// use axum::{Router, http::HeaderMap, routing::get};
    /// use weave::{App, Sessions, SigningKey};
    ///
    /// async fn who(
    ///     axum::Extension(sessions): axum::Extension<Sessions>,
    ///     headers: HeaderMap,
    /// ) -> String {
    ///     sessions.read(&headers).unwrap_or_default()
    /// }
    ///
    /// let app = App::new()
    ///     .sessions(Sessions::new(SigningKey::random()))
    ///     .api(Router::new().route("/api/who", get(who)));
    /// ```
    ///
    /// A handler is a normal axum handler. It gets each value of [`App::state`]
    /// as `Extension<T>`, and the value of [`App::sessions`] as
    /// `Extension<Sessions>`. A value of the same type that [`App::middleware`]
    /// put into the request wins. A [`crate::Cookie`] can be a part of an answer:
    /// `(cookie, StatusCode::NO_CONTENT)`.
    ///
    /// The rules, which [`App::merge`] does not have:
    ///
    /// - A request with another method than GET, HEAD and OPTIONS must come from
    ///   this site: see [`Security::no_origin_check`]. Otherwise it gives 403 and
    ///   the handler does not run. So a GET must not change data. The check is no
    ///   login: a client that is not a browser passes, and the handler must check
    ///   who asks.
    /// - The handler has the time of [`App::timeout`] to answer, with the reading
    ///   of the body, or the status is 500. The body of the answer, for example an
    ///   event stream, has no limit.
    /// - An extractor that reads the whole body, such as `Json`, reads at most
    ///   [`App::body_limit`] bytes, or the status is 413. A route can have a
    ///   `DefaultBodyLimit` of its own. A handler that takes the raw `Body`
    ///   counts itself.
    /// - A panic gives 500 without its text.
    /// - An answer has `cache-control: no-store`, unless the route sets another.
    /// - A path below `/api/` that nothing serves gives 404, and a method that a
    ///   path does not have 405.
    ///
    /// These errors are JSON with the fields of [`crate::ServerFnError`]. Each 413
    /// that is a plain text is written again so. Any other error stays as the
    /// handler, the extractor or a `method_not_allowed_fallback` made it.
    ///
    /// A fallback of the router is not used. A second call adds more routes. Two
    /// routes with the same path and method are an error: axum panics in
    /// [`App::into_router`], or here for two routers of `api`.
    #[must_use]
    pub fn api(mut self, router: Router) -> Self {
        let router = router.reset_fallback();
        self.api = Some(match self.api {
            Some(api) => api.merge(router),
            None => router,
        });
        self
    }

    /// Adds axum routes of the app without the rules of [`App::api`], for example
    /// a webhook with a signature: they have no check of the origin, no limit for
    /// the time or the body, and no value of [`App::state`]. A page with the same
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
    /// [`App::api`] and [`App::merge`]. The server does not compress an image (SVG is
    /// compressed), an event stream, a response below 32 bytes, or a response
    /// that already has `content-encoding`. Turn it off when a proxy in front
    /// of the server compresses.
    ///
    /// The browser package, the files of `public/` and the files of
    /// `weave_surface::assets_router` are compressed one time, at the first
    /// request. The server keeps at most 32 MiB of them in memory. A file over
    /// 8 MiB is compressed for each request, and so is each file in the
    /// development mode.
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

    /// Gives the app a name, colors and icons for the home screen of a phone:
    /// see [`WebApp`]. The server serves `/manifest.webmanifest`, unless the
    /// folder of the static files has a file of that name, and each page gets
    /// the elements of `<head>` that it does not have. A route of the app or of
    /// [`App::merge`] with that path is an error: axum panics in
    /// [`App::into_router`].
    #[must_use]
    pub fn web_app(mut self, web_app: WebApp) -> Self {
        self.web_app = Some(web_app);
        self
    }

    /// Tells each page the version of the app, so that an island can know with
    /// [`crate::new_version`] that a newer one is there. The server answers
    /// `/_weave/version.txt`, and each page with a `<head>` has
    /// `<meta name="weave-version">`. [`App::dev`] turns it off.
    #[must_use]
    pub fn version(mut self, version: Version) -> Self {
        self.version = Some(version);
        self
    }

    /// Whether the folder of the static files has its own web manifest.
    fn has_manifest_file(&self) -> bool {
        self.public_dir.join(crate::web_app::MANIFEST).is_file()
    }

    /// Sets what [`App::export`] writes: see [`StaticSite`].
    #[must_use]
    pub fn static_site(mut self, static_site: StaticSite) -> Self {
        self.static_site = static_site;
        self
    }

    /// Sets the security headers: see [`Security`]. Without this call, the app
    /// has [`Security::new`].
    #[must_use]
    pub fn security(mut self, security: Security) -> Self {
        self.security = security;
        self
    }

    /// Gives the app signed cookies and sessions: see [`Sessions`]. A page
    /// reads a session with [`PageRequest::session`].
    ///
    /// When a request carries the session cookie or a signed cookie, or the
    /// response sets one, the response of a page has `cache-control: no-store`,
    /// unless the page sets `cache-control` itself. A second call replaces the first one.
    #[must_use]
    pub fn sessions(mut self, sessions: Sessions) -> Self {
        self.sessions = Some(sessions);
        self
    }

    /// Sets how long a request may wait for the page functions. It is 30
    /// seconds at the start, and `None` removes the limit. A page that takes
    /// longer gives status 500. The error page or the 404 page of the request
    /// has only the time that is left.
    ///
    /// The functions of [`crate::Sitemap::entries`] have this limit together.
    /// A route of [`App::api`] has this limit until it answers. It does not
    /// apply to the routes of [`App::merge`]. It can stop a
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
    /// A route of [`App::api`] gets a clone as `Extension<T>`. For a page, the
    /// server clones nothing: the value stays in one place, and a page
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
    /// [`App::api`] and [`App::merge`], the static files, the 404 page and the answer 405. The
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

    /// Enable or disable in-place updates for eligible POST forms.
    /// By default Weave swaps the response region and remounts its islands.
    /// Islands outside that region keep their state. Add `data-weave-reload`
    /// to a form to request a full navigation for that form alone.
    /// Standard HTML submission also works with JavaScript disabled.
    #[must_use]
    pub fn enhance_forms(mut self, on: bool) -> Self {
        self.enhance_forms = on;
        self
    }

    /// Turns streaming of `<Suspense>` on or off. It is on at the start.
    ///
    /// When a boundary of a page is not ready at its first poll, the server
    /// sends the page with the fallbacks, then each part when it is ready.
    /// With `false` it waits for all boundaries and sends one document.
    #[must_use]
    pub fn streaming(mut self, on: bool) -> Self {
        self.streaming = on;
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
