//! Assemble HTTP routes, fallbacks and outer middleware in host order.

use axum::Router;
use axum::extract::{Query, RawPathParams, Request};
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, Uri};
use axum::middleware::map_response;
use axum::response::Response;
use axum::routing::{get, post};
use std::collections::HashMap;
use std::sync::Arc;
use tower_http::compression::CompressionLayer;

use super::request::{accept, page_request, params_of, respond_server_fn};
use super::response::{Asked, NOT_FOUND_PAGE, not_found, respond};
use super::{App, Layout, Route, Shared, api, deadline, export, foreign};
use crate::asset_url::{Assets, Log, Scope};
use crate::compressed::{Cache, Limits};
use crate::frame::Reported;
use crate::page::Form;
use crate::server_fn::ServerFnRoute;
use crate::sitemap::Written;
use crate::web_app::MANIFEST;
use crate::{assets, dev, new_version};

impl App {
    /// Builds the axum router: one route for each page, the routes of
    /// [`App::api`] and [`App::merge`], `/sitemap.xml` and `/robots.txt` of [`App::site`],
    /// `/_weave/` for the browser package, then the static files, then the 404
    /// page. The compression and the security headers wrap all of them.
    pub fn into_router(self) -> Router {
        self.router(None)
    }

    /// The router of [`App::into_router`]. With `export`, it serves no static
    /// file and it has the route of the 404 page.
    pub(super) fn router(self, export: Option<Arc<Written>>) -> Router {
        let hidden = self.site.as_ref().is_some_and(|site| !site.indexable);
        let files = self.site.as_ref().map(|site| {
            let pages = self.routes.iter().map(|route| &route.path);
            let pages = pages.filter(|path| !path.contains('{')).cloned().collect();
            site.router(pages, self.timeout, &self.base_path, export.clone())
        });
        let manifest_file = self.web_app.is_some() && self.has_manifest_file();
        let web_app = self.web_app.as_ref().map(|web_app| {
            let checked = web_app.check(&self.public_dir);
            // An export lists the problems itself.
            if export.is_none() {
                for problem in &checked.problems {
                    eprintln!("weave: {problem}");
                }
                if manifest_file {
                    eprintln!(
                        "weave: web app: the file {MANIFEST} of the public folder \
                         is served, not the manifest of `App::web_app`"
                    );
                }
            }
            Arc::new(checked)
        });
        let security = Arc::new(self.security);
        let development = self.dev.is_some();
        let nest = if self.nest_base_path {
            self.base_path.clone()
        } else {
            String::new()
        };
        // The development mode uses the plain names.
        let hash = match (&self.dev, &self.package) {
            (None, Some(package)) => assets::hash_folder(&self.package_dir, package),
            _ => None,
        };
        // The development mode loads the page again, so it has no version.
        let version = self
            .version
            .as_ref()
            .filter(|_| self.dev.is_none())
            .and_then(
                |version| match version.value(hash.as_deref().unwrap_or_default()) {
                    Ok(text) => Some(text),
                    Err(reason) => {
                        // An export lists the problems itself.
                        if export.is_none() {
                            eprintln!("weave: version: {reason}; there is no version");
                        }
                        None
                    }
                },
            );
        let public = Assets::new(
            self.public_dir.clone(),
            self.base_path.clone(),
            self.dev.is_some(),
        );
        let shared = Arc::new(Shared {
            layout: self.layout,
            not_found: self.not_found,
            error: self.error,
            package: self.package,
            package_folder: hash
                .as_ref()
                .map(|hash| format!("{hash}/"))
                .unwrap_or_default(),
            islands: self.islands,
            public_dir: self.public_dir,
            assets: Arc::new(public),
            base_path: self.base_path.clone(),
            enhance_forms: self.enhance_forms,
            streaming: self.streaming,
            dev: self.dev.clone(),
            site: self.site,
            security: Arc::clone(&security),
            timeout: self.timeout,
            state: Arc::new(self.state),
            body_limit: self.body_limit,
            file_limit: self.file_limit,
            part_limit: self.part_limit,
            sessions: self.sessions,
            public_files: export.is_none(),
            web_app: web_app.clone(),
            version: version.clone(),
            unframed: Reported::default(),
        });
        let mut router = Router::new();
        if export.is_some() {
            let shared = Arc::clone(&shared);
            router = router.route(
                export::NOT_FOUND_ROUTE,
                get(move |request: Request| {
                    let shared = Arc::clone(&shared);
                    async move { export::not_found_page(request, &shared).await }
                }),
            );
        }
        if let Some(web_app) = web_app.filter(|_| !manifest_file) {
            let shared = Arc::clone(&shared);
            router = router.route(
                &format!("/{MANIFEST}"),
                get(move |request: Request| {
                    let log = request.extensions().get::<Log>().cloned();
                    let assets = Scope::new(Arc::clone(&shared.assets), log);
                    let response = web_app.respond(request.headers(), &shared.base_path, &assets);
                    async move { response }
                }),
            );
        }
        if let Some(version) = version {
            let headers = [
                (CONTENT_TYPE, "text/plain; charset=utf-8"),
                (CACHE_CONTROL, "no-store"),
            ];
            router = router.route(
                new_version::PATH,
                get(move || async move { (headers, version) }),
            );
        }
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
                .unwrap_or_else(|| shared.layout.iter().cloned().collect())
                .into();
            // The name of the route in a message.
            let name: Arc<str> = path.as_str().into();
            let mut route = get({
                let (handler, layouts, shared, name) = (
                    handler,
                    Arc::clone(&layouts),
                    Arc::clone(&shared),
                    Arc::clone(&name),
                );
                move |params: RawPathParams,
                      Query(query): Query<HashMap<String, String>>,
                      uri: Uri,
                      headers: HeaderMap,
                      request: Request| {
                    let head = request.method() == Method::HEAD;
                    let request = page_request(
                        &uri,
                        params_of(&params),
                        query,
                        headers,
                        &shared,
                        request.into_parts().0.extensions,
                        Form::default(),
                    );
                    let (handler, layouts, shared, name) = (
                        Arc::clone(&handler),
                        Arc::clone(&layouts),
                        Arc::clone(&shared),
                        Arc::clone(&name),
                    );
                    async move {
                        let deadline = deadline(shared.timeout);
                        let asked = Asked::get(&name, head);
                        respond(&handler, request, &layouts, &shared, deadline, asked).await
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
                        let (action, layouts, shared, name) = (
                            Arc::clone(&action),
                            Arc::clone(&layouts),
                            Arc::clone(&shared),
                            Arc::clone(&name),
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
                            let asked = Asked::post(&name);
                            respond(&action, request, &layouts, &shared, deadline, asked).await
                        }
                    },
                );
            }
            router = router.route(&path, route);
        }
        let has_api = self.api.is_some();
        if let Some(routes) = self.api {
            router = router.merge(api::wrap(routes, &shared));
        }
        if let Some(extra) = self.extra {
            router = router.merge(extra);
        }
        if let Some(files) = files {
            router = router.merge(files);
        }
        let outer = Arc::clone(&shared);
        let mut router = router
            .merge(assets::router(self.package_dir, hash))
            .fallback(
                move |method: Method,
                      Query(query): Query<HashMap<String, String>>,
                      uri: Uri,
                      headers: HeaderMap,
                      request: Request| {
                    let shared = Arc::clone(&shared);
                    async move {
                        if (method == Method::GET || method == Method::HEAD)
                            && shared.public_files
                            && let Some(file) =
                                assets::public_file(&shared.public_dir, uri.path(), &headers).await
                        {
                            return file;
                        }
                        if has_api && let Some(answer) = api::unknown_path(uri.path()) {
                            return answer;
                        }
                        let head = method == Method::HEAD;
                        let request = page_request(
                            &uri,
                            HashMap::new(),
                            query,
                            headers,
                            &shared,
                            request.into_parts().0.extensions,
                            Form::default(),
                        );
                        let asked = Asked::get(NOT_FOUND_PAGE, head);
                        not_found(request, &shared, deadline(shared.timeout), asked).await
                    }
                },
            );
        for wrap in self.middleware {
            router = wrap(router);
        }
        router = foreign::wrap(router, &outer);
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
            // The development mode builds again and again: it keeps nothing.
            if !development {
                router = Cache::new(nest, Limits::default()).wrap(router);
            }
            router.layer(CompressionLayer::new())
        } else {
            router
        }
    }
}

/// For a site that is not indexable: see [`crate::Site::indexable`].
async fn noindex(mut response: Response) -> Response {
    response.headers_mut().insert(
        HeaderName::from_static("x-robots-tag"),
        HeaderValue::from_static("noindex, nofollow"),
    );
    response
}
