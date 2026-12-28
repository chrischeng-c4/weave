//! Execute page handlers, apply layouts and construct success or error responses.

use super::{Handler, Layout, Shared, stream};
use crate::document::{self, Document};
use crate::metadata::Metadata;
use crate::page::{Outcome, PageRequest, PageResult};
use crate::redirect::Kind;
use crate::{assets, frame, links, redirect};
use axum::http::header::{
    CACHE_CONTROL, CONTENT_SECURITY_POLICY, CONTENT_SECURITY_POLICY_REPORT_ONLY, LOCATION,
    SET_COOKIE,
};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{Html, IntoResponse, Response};
use futures_util::FutureExt;
use percent_encoding::{AsciiSet, CONTROLS, utf8_percent_encode};
use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use tokio::time::Instant;
use weave_view::{View, el};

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

/// What a browser encodes in a path, of the characters that
/// `normalize_base_path` takes. It keeps a `%`.
const PATH: &AsciiSet = &CONTROLS.add(b'^').add(b'`').add(b'{').add(b'}');

/// The base path as a browser writes it in the path of an address: the scripts
/// compare the two.
fn in_address(base_path: &str) -> String {
    utf8_percent_encode(base_path, PATH).to_string()
}

/// The names of the special pages in a message.
pub(super) const NOT_FOUND_PAGE: &str = "the 404 page";
const ERROR_PAGE: &str = "the error page";
const RENDER_PANIC: &str = "a layout or an island panicked";

/// What the response depends on, beside the page.
#[derive(Clone, Copy)]
pub(super) struct Asked<'a> {
    /// The method is HEAD: nobody reads the parts.
    head: bool,
    /// The answer to a form post: see [`App::action`].
    post: bool,
    /// The route or the special page, for a message.
    route: &'a str,
    /// Why the headers of the response take the frame away.
    refused: Option<&'static str>,
    /// See [`crate::Sessions::changed`].
    changed: Option<Option<[u8; 32]>>,
}

impl<'a> Asked<'a> {
    pub(super) fn get(route: &'a str, head: bool) -> Self {
        Self {
            head,
            post: false,
            route,
            refused: None,
            changed: None,
        }
    }

    pub(super) fn post(route: &'a str) -> Self {
        Self {
            post: true,
            ..Self::get(route, false)
        }
    }

    /// The same, for a page whose headers the response gets.
    fn with_headers(self, headers: &HeaderMap, request: &HeaderMap, shared: &Shared) -> Self {
        let sessions = shared.sessions.as_ref();
        let changed = sessions.and_then(|sessions| sessions.changed(request, headers));
        let refused = if has_policy(headers) {
            Some("it sets its own content security policy")
        } else {
            changed.map(|_| "its response changes the session")
        };
        // A change that the first call found wins: the browser gets the cookies
        // of that call last. A change by a later call counts too (ADR 0031).
        Self {
            refused: self.refused.or(refused),
            changed: self.changed.or(changed),
            ..self
        }
    }
}

/// Whether a page sets a content security policy itself.
fn has_policy(headers: &HeaderMap) -> bool {
    headers.contains_key(CONTENT_SECURITY_POLICY)
        || headers.contains_key(CONTENT_SECURITY_POLICY_REPORT_ONLY)
}

/// A document, and the boundaries that it still waits for.
struct Page {
    document: Document,
    parts: Option<stream::Parts>,
    /// The parts that failed, when the document has their error view.
    broken: Vec<String>,
}

impl From<Document> for Page {
    fn from(document: Document) -> Self {
        Self {
            document,
            parts: None,
            broken: Vec::new(),
        }
    }
}

/// `layouts` go from the outside to the inside, so the last one wraps first.
///
/// The `Head` items are taken after each step, so their order does not depend
/// on the place of `Head` in a layout: the outer layout is first, then the
/// metadata and then the page. The last item of a kind wins, so the metadata
/// wins over the layouts, and a `Head` of the page wins over the metadata.
async fn html(
    mut view: View,
    layouts: &[Layout],
    meta: Option<&Metadata>,
    request: &PageRequest,
    shared: &Shared,
    deadline: Option<Instant>,
    asked: Asked<'_>,
) -> Result<Page, &'static str> {
    // One guard wraps layouts, settling and rendering, so any panic becomes
    // the error page instead of unwinding the request task.
    AssertUnwindSafe(async move {
        let (path, assets) = (request.path.as_str(), &request.assets);
        let page = weave_view::take_head(&mut view);
        let mut steps = Vec::with_capacity(layouts.len());
        for layout in layouts.iter().rev() {
            view = layout.apply(view, request);
            steps.push(weave_view::take_head(&mut view));
        }
        let mut head: Vec<View> = steps.into_iter().rev().flatten().collect();
        if !shared.base_path.is_empty() {
            head.push(
                el("meta")
                    .attr("name", "weave-base-path")
                    .attr("content", in_address(&shared.base_path))
                    .into(),
            );
        }
        if let Some(version) = &shared.version {
            head.push(
                el("meta")
                    .attr("name", "weave-version")
                    .attr("content", version.clone())
                    .into(),
            );
        }
        if let Some(meta) = meta {
            head.extend(meta.head(shared.site.as_ref(), &shared.base_path, path));
        }
        head.extend(page);
        let defaults = shared
            .web_app
            .as_ref()
            .map_or_else(Vec::new, |web_app| web_app.head(&shared.base_path, assets));
        // A HEAD request never waits for a part.
        let wait = !shared.streaming && !asked.head;
        let mut broken = stream::settle(&mut view, wait, deadline, path).await;
        let bare = shared.security.strict_style_attributes();
        let mut ids = stream::ids();
        let streamed =
            assets.render(|| weave_view::render_streamed(view, head, defaults, bare, &mut ids));
        stream::report_dropped(streamed.dropped, path);
        stream::report(&streamed.messages, path);
        broken.extend(stream::parts_that_failed(streamed.messages));
        let (mut rendered, shell) = (streamed.rendered, streamed.shell);
        stream::report_misplaced(shell.misplaced, path);
        let framed = frame::mark(&mut rendered, &shell, asked.refused, asked.changed, || {
            let (package, folder) = (shared.package.as_deref(), &shared.package_folder);
            frame::Server {
                base_path: &shared.base_path,
                session: shared
                    .sessions
                    .as_ref()
                    .and_then(|sessions| sessions.frame_value(&request.headers)),
                script: Some(links::script(shared.enhance_forms)),
                loader: document::loader(package, folder, &shared.base_path),
                version: shared.version.as_deref(),
                dev: shared.dev.as_deref(),
            }
        });
        if let Err(reason) = framed {
            shared.unframed.report(asked.route, &reason);
        }
        if meta.is_some() && !rendered.html.contains("</head>") {
            eprintln!("weave: {path}: the document has no <head>, so the metadata is not written");
        }
        let streams = !streamed.waiting.is_empty();
        let (document, late_loader) = document::page(
            rendered,
            shared.package.as_deref(),
            &shared.package_folder,
            shared.dev.as_deref(),
            &shared.base_path,
            shared.enhance_forms,
            shared.islands,
            bare,
            shell.region.is_some(),
            document::Boundaries {
                wrappers: streamed.wrappers > 0,
                waiting: streams,
            },
        );
        if !streams {
            return Page {
                broken,
                ..document.into()
            };
        }
        let parts = stream::Parts::new(streamed.waiting, ids, &document, late_loader, path).limits(
            deadline,
            bare,
            assets.clone(),
        );
        Page {
            document,
            parts: Some(parts),
            broken,
        }
    })
    .catch_unwind()
    .await
    .map_err(|_| RENDER_PANIC)
}

/// The response for a document: its content security policy, then the headers
/// of the page. A page that sets a policy header gets no policy of weave.
fn answer(
    status: StatusCode,
    page: Page,
    headers: &HeaderMap,
    request: &HeaderMap,
    shared: &Shared,
) -> Response {
    let Page {
        document,
        parts,
        broken,
    } = page;
    let own = has_policy(headers);
    let policy = if own {
        None
    } else {
        shared.security.policy(&document)
    };
    let mut response = match parts {
        None => (status, Html(document.html)).into_response(),
        Some(parts) => {
            let blocked = (!own).then(|| Arc::clone(&shared.security));
            (
                status,
                Html(parts.body(document.html, document.end, blocked)),
            )
                .into_response()
        }
    };
    if let Some((name, value)) = policy {
        response.headers_mut().insert(name, value);
    }
    if !broken.is_empty() {
        response.extensions_mut().insert(Broken(broken));
    }
    with(private(response, request, headers, shared), headers)
}

/// A response that can belong to one user is not kept: the request carries the
/// session or a signed cookie, or the response sets one. A `cache-control` of the page replaces
/// this one, so call it before [`with`].
fn private(
    mut response: Response,
    request: &HeaderMap,
    headers: &HeaderMap,
    shared: &Shared,
) -> Response {
    if let Some(sessions) = &shared.sessions
        && sessions.is_private(request, headers)
    {
        response
            .headers_mut()
            .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    response
}

pub(super) async fn respond(
    handler: &Handler,
    request: PageRequest,
    layouts: &[Layout],
    shared: &Shared,
    deadline: Option<Instant>,
    asked: Asked<'_>,
) -> Response {
    let action = asked.post;
    let again = request.clone();
    let (outcome, headers, meta) = run(handler, request, deadline).await.into_parts();
    match outcome {
        Outcome::View(view, status) => {
            let meta = meta.as_deref();
            let page_asked = asked.with_headers(&headers, &again.headers, shared);
            let page = match html(view, layouts, meta, &again, shared, deadline, page_asked).await {
                Ok(page) => page,
                Err(error) => return failed(again, error, shared, deadline, asked).await,
            };
            let status = status.unwrap_or(StatusCode::OK);
            let mut response = answer(status, page, &headers, &again.headers, shared);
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
            kind,
        } => {
            // A `location` header of the page would replace the checked target.
            if headers.contains_key(LOCATION) {
                let error = "a redirect cannot also set the `location` header";
                return failed(again, error, shared, deadline, asked).await;
            }
            // A browser sends the post again after 308, so an action never gives it.
            let kind = match kind {
                Kind::Permanent if action => Kind::See,
                kind => kind,
            };
            match redirect::response(&target, external, kind, &shared.base_path) {
                Ok(response) => with(
                    private(response, &again.headers, &headers, shared),
                    &headers,
                ),
                Err(error) => failed(again, &error, shared, deadline, asked).await,
            }
        }
        // A route with a parameter at the root, for example `/{city}`, also
        // matches `/style.css`. When its page has nothing for that name, the
        // static file gets its turn before the 404 page.
        Outcome::NotFound => {
            if !action
                && shared.public_files
                && let Some(file) =
                    assets::public_file(&shared.public_dir, &again.path, &again.headers).await
            {
                return file;
            }
            // With a header of the route that takes the frame away, the route is
            // why there is none.
            let mut asked = asked.with_headers(&headers, &again.headers, shared);
            if asked.refused.is_none() {
                asked.route = NOT_FOUND_PAGE;
            }
            let mut response = not_found(again, shared, deadline, asked).await;
            // The 404 page cannot let a cache keep a cookie of the page. Its
            // own `cache-control` of the page still wins in `with`.
            if shared
                .sessions
                .as_ref()
                .is_some_and(|sessions| sessions.sets_private(&headers))
            {
                response
                    .headers_mut()
                    .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
            }
            with(response, &headers)
        }
        Outcome::Error(error) => failed(again, &error, shared, deadline, asked).await,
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
pub(super) async fn special(
    handler: Option<&Handler>,
    request: PageRequest,
    status: StatusCode,
    shared: &Shared,
    deadline: Option<Instant>,
    asked: Asked<'_>,
) -> Option<Response> {
    let again = request.clone();
    let (outcome, headers, meta) = run(handler?, request, deadline).await.into_parts();
    let view = match outcome {
        Outcome::View(view, _) => view,
        Outcome::Error(error) => {
            eprintln!("weave: {}: {error}", again.path);
            return None;
        }
        _ => return None,
    };
    let layouts: Vec<Layout> = shared.layout.iter().cloned().collect();
    let meta = meta.as_deref();
    let asked = asked.with_headers(&headers, &again.headers, shared);
    let page = match html(view, &layouts, meta, &again, shared, deadline, asked).await {
        Ok(page) => page,
        Err(error) => {
            eprintln!("weave: {}: {error}", again.path);
            return None;
        }
    };
    Some(answer(status, page, &headers, &again.headers, shared))
}

pub(super) async fn not_found(
    request: PageRequest,
    shared: &Shared,
    deadline: Option<Instant>,
    asked: Asked<'_>,
) -> Response {
    let status = StatusCode::NOT_FOUND;
    let headers = request.headers.clone();
    let page = shared.not_found.as_ref();
    match special(page, request, status, shared, deadline, asked).await {
        Some(page) => page,
        None => {
            let page = document::plain(
                document::NOT_FOUND,
                shared.dev.as_deref(),
                &shared.base_path,
            );
            answer(status, page.into(), &HeaderMap::new(), &headers, shared)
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
    asked: Asked<'_>,
) -> Response {
    eprintln!("weave: {}: {error}", request.path);
    let failure = Failure(error.to_owned());
    let mut response = error_page(request, shared, deadline, asked).await;
    // The static export says why a page failed.
    response.extensions_mut().insert(failure);
    response
}

/// Why a response is the error page.
#[derive(Clone)]
pub(super) struct Failure(pub(super) String);

/// The parts of the page that failed: the static export does not publish
/// their error views.
#[derive(Clone)]
pub(super) struct Broken(pub(super) Vec<String>);

async fn error_page(
    request: PageRequest,
    shared: &Shared,
    deadline: Option<Instant>,
    asked: Asked<'_>,
) -> Response {
    let status = StatusCode::INTERNAL_SERVER_ERROR;
    let headers = request.headers.clone();
    let page = shared.error.as_ref();
    let asked = Asked {
        route: ERROR_PAGE,
        ..asked
    };
    match special(page, request, status, shared, deadline, asked).await {
        Some(page) => page,
        None => {
            let page = document::plain(document::ERROR, shared.dev.as_deref(), &shared.base_path);
            answer(status, page.into(), &HeaderMap::new(), &headers, shared)
        }
    }
}
