//! The static export of an app (ADR 0021): each page is a GET through the
//! router in this process.

mod files;
mod headers;
mod pages;
mod path;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::Path;
use std::sync::Arc;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::extract::Request;
use axum::http::header::{
    CONTENT_LENGTH, CONTENT_SECURITY_POLICY, CONTENT_SECURITY_POLICY_REPORT_ONLY, CONTENT_TYPE,
    LOCATION, SET_COOKIE,
};
use axum::http::{HeaderMap, HeaderValue, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use futures_util::StreamExt;
use futures_util::stream;
use tower::ServiceExt;

use self::files::{Content, Source, Tree};
use super::request::page_request;
use super::response::{Asked, Broken, Failure, NOT_FOUND_PAGE, not_found, special};
use super::{App, Shared, deadline};
use crate::asset_url::{Log, Use};
use crate::page::Form;
use crate::security::Security;
use crate::sitemap::Written;
use crate::web_app::MANIFEST;
use crate::{assets, base_path, new_version};

/// The route of the 404 page in the router of an export. No page has a path
/// with a part that starts with `.`.
pub(super) const NOT_FOUND_ROUTE: &str = "/.weave/404";

/// How many pages run at the same time.
const AT_ONCE: usize = 8;

/// Why a static export wrote nothing: each problem, sorted by path.
pub struct ExportError(Vec<String>);

impl ExportError {
    /// One line for each problem.
    pub fn problems(&self) -> &[String] {
        &self.0
    }
}

impl fmt::Display for ExportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "the static export failed: {}", self.0.join("; "))
    }
}

impl fmt::Debug for ExportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl std::error::Error for ExportError {}

/// The 404 page, as the server shows it, for the file `404.html`.
pub(super) async fn not_found_page(request: Request, shared: &Shared) -> Response {
    let request = page_request(
        &Uri::from_static("/404.html"),
        std::collections::HashMap::new(),
        std::collections::HashMap::new(),
        request.headers().clone(),
        shared,
        request.into_parts().0.extensions,
        Form::default(),
    );
    let deadline = deadline(shared.timeout);
    let asked = Asked::get(NOT_FOUND_PAGE, false);
    let Some(page) = shared.not_found.as_ref() else {
        return not_found(request, shared, deadline, asked).await;
    };
    let status = StatusCode::NOT_FOUND;
    match special(Some(page), request, status, shared, deadline, asked).await {
        Some(response) => response,
        // The server would show its own 404 page. A file must not hide that.
        None => {
            let mut response = StatusCode::INTERNAL_SERVER_ERROR.into_response();
            response
                .extensions_mut()
                .insert(Failure("the 404 page of the app failed".to_owned()));
            response
        }
    }
}

/// One GET of the export.
struct Job {
    /// The path as the app wrote it, for the messages.
    label: String,
    /// What the router gets, with the prefix of a nested app.
    url: String,
    /// The parts of the file name.
    file: Vec<String>,
    kind: Kind,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Page,
    NotFound,
    /// `sitemap.xml`, `robots.txt` or the web manifest.
    SiteFile,
}

/// What the checks of the responses need.
struct Checks {
    /// The headers of the server itself on each response.
    usual: HeaderMap,
    /// The start of the loader of a package that has no manifest.
    plain_loader: Option<String>,
    problems: Vec<String>,
    warnings: BTreeSet<String>,
}

impl Checks {
    fn new(security: &Security, plain_loader: Option<String>) -> Self {
        let mut usual = HeaderMap::new();
        security.apply(&mut usual);
        usual.insert(
            CONTENT_TYPE,
            HeaderValue::from_static("text/html; charset=utf-8"),
        );
        Self {
            usual,
            plain_loader,
            problems: Vec::new(),
            warnings: BTreeSet::new(),
        }
    }

    fn problem(&mut self, label: &str, text: impl fmt::Display) {
        self.problems
            .push(format!("{}: {text}", label.escape_debug()));
    }

    /// The text of the file, or `None` when the response cannot be a file.
    fn page(&mut self, job: &Job, response: Answer) -> Option<Vec<u8>> {
        let Answer {
            status,
            headers,
            failure,
            broken,
            body,
        } = response;
        let label = job.label.as_str();
        let wanted = match job.kind {
            Kind::NotFound => StatusCode::NOT_FOUND,
            Kind::Page | Kind::SiteFile => StatusCode::OK,
        };
        if status != wanted {
            let why = match (failure, headers.get(LOCATION)) {
                (Some(failure), _) => format!(": {failure}"),
                (None, Some(target)) => {
                    format!(
                        ", a redirect to {}",
                        String::from_utf8_lossy(target.as_bytes())
                    )
                }
                (None, None) => String::new(),
            };
            self.problem(
                label,
                format_args!("the status is {}{why}", status.as_u16()),
            );
            return None;
        }
        if let Some(reason) = broken.first() {
            self.problem(label, reason);
            return None;
        }
        if headers.contains_key(SET_COOKIE) {
            self.problem(label, "the response sets a cookie (set-cookie)");
            return None;
        }
        if job.kind == Kind::SiteFile {
            if String::from_utf8_lossy(&body).contains("<sitemapindex") {
                self.problem(label, "the sitemap needs more than one file");
                return None;
            }
            return Some(body);
        }
        let Ok(html) = String::from_utf8(body) else {
            self.problem(label, "the page is not UTF-8");
            return None;
        };
        if let Some(loader) = &self.plain_loader
            && html.contains(loader)
        {
            self.problem(
                label,
                "the page loads the browser package, which has no manifest; use `weave build`",
            );
            return None;
        }
        let mut robots = Vec::new();
        for value in headers.get_all("x-robots-tag") {
            let Ok(value) = value.to_str() else {
                self.problem(label, "the header `x-robots-tag` is not text");
                return None;
            };
            robots.push(headers::robots(value));
        }
        let mut policies = Vec::new();
        for value in headers.get_all(CONTENT_SECURITY_POLICY) {
            let Ok(value) = value.to_str() else {
                self.problem(label, "the header `content-security-policy` is not text");
                return None;
            };
            policies.extend(headers::policy(value));
        }
        if headers.contains_key(CONTENT_SECURITY_POLICY_REPORT_ONLY) {
            self.warnings.insert(
                "a report-only content security policy cannot be kept in a file".to_owned(),
            );
        }
        for (name, value) in &headers {
            let kept = [
                CONTENT_SECURITY_POLICY,
                CONTENT_SECURITY_POLICY_REPORT_ONLY,
                CONTENT_LENGTH,
            ]
            .contains(name)
                || name.as_str() == "x-robots-tag"
                || self.usual.get(name) == Some(value);
            if !kept {
                self.warnings.insert(format!(
                    "{}: the header `{name}` is not kept in a file",
                    label.escape_debug()
                ));
            }
        }
        Some(headers::write(html, &policies, &robots).into_bytes())
    }
}

/// A response with its whole body.
struct Answer {
    status: StatusCode,
    headers: HeaderMap,
    failure: Option<String>,
    broken: Vec<String>,
    body: Vec<u8>,
}

/// One GET through the router, in a task of its own, so a panic of a
/// middleware is one problem.
async fn get(router: Router, url: String, assets: Log) -> Result<Answer, String> {
    let mut request = Request::get(url)
        .body(Body::empty())
        .map_err(|_| "it is not a URL".to_owned())?;
    request.extensions_mut().insert(assets);
    let task = tokio::spawn(async move {
        let response = match router.oneshot(request).await {
            Ok(response) => response,
            Err(never) => match never {},
        };
        let (parts, body) = response.into_parts();
        let body = to_bytes(body, usize::MAX)
            .await
            .map_err(|error| format!("the body cannot be read: {error}"))?;
        Ok(Answer {
            status: parts.status,
            headers: parts.headers,
            failure: parts.extensions.get::<Failure>().map(|why| why.0.clone()),
            broken: parts
                .extensions
                .get::<Broken>()
                .map_or_else(Vec::new, |broken| broken.0.clone()),
            body: body.into(),
        })
    });
    task.await.map_err(|_| "the request panicked".to_owned())?
}

impl App {
    /// Writes the pages of the app as files into `dir`, for a static file
    /// host: see ADR 0021 and [`crate::StaticSite`].
    ///
    /// Each page is a GET through the router of the app, in this process, so
    /// layouts, middleware and metadata are the same as on the server. The
    /// files of the folder of the static files and of the browser package are
    /// copied. `weave build --static` calls it through [`crate::serve`]. An app
    /// that does not use that function calls this one.
    ///
    /// `dir` must be empty or not exist. Warnings go to the standard error
    /// stream.
    ///
    /// # Errors
    ///
    /// All problems of the pages together. Nothing is written then.
    pub async fn export(self, dir: impl AsRef<Path>) -> Result<(), ExportError> {
        let dir = dir.as_ref();
        // Also the sign for `weave build --static` that the export started.
        let folder = files::Folder::new(dir, &self.public_dir)
            .map_err(|text| ExportError(vec![format!("{}: {text}", dir.display())]))?;
        match self.render().await {
            Ok(files) => folder.write(files).map_err(|text| ExportError(vec![text])),
            Err(mut problems) => {
                folder.discard();
                problems.sort();
                Err(ExportError(problems))
            }
        }
    }

    /// Every file of the export, or every problem.
    async fn render(mut self) -> Result<Vec<(Vec<String>, Content)>, Vec<String>> {
        self.streaming = false;
        self.compression = false;
        self.dev = None;

        let package = self.package.clone();
        let hash = package
            .as_deref()
            .and_then(|package| assets::hash_folder(&self.package_dir, package));
        let prefix = self.base_path.clone();
        let plain_loader = match (&package, &hash) {
            (Some(package), None) => Some(format!("\"{prefix}/_weave/{package}.js\"")),
            _ => None,
        };
        let mut checks = Checks::new(&self.security, plain_loader);
        if !self.server_fns.is_empty() {
            checks.warnings.insert(
                "the app has server functions, which a static host does not have".to_owned(),
            );
        }
        if self.api.is_some() {
            checks.warnings.insert(
                "the app has routes of `App::api`, which a static host does not have".to_owned(),
            );
        }
        if self.extra.is_some() {
            checks.warnings.insert(
                "the app has routes of `App::merge`, which a static host does not have".to_owned(),
            );
        }

        let mut manifest = false;
        if let Some(web_app) = &self.web_app {
            checks
                .problems
                .extend(web_app.check(&self.public_dir).problems);
            manifest = !self.has_manifest_file();
            if !manifest {
                checks.warnings.insert(format!(
                    "the file {MANIFEST} of the public folder is written, \
                     not the manifest of `App::web_app`"
                ));
            }
        }

        // The router gives the pages the same text.
        let version = self.version.as_ref().and_then(|version| {
            match version.value(hash.as_deref().unwrap_or_default()) {
                Ok(text) => Some(text),
                Err(reason) if version.is_text() => {
                    checks.problem("version", reason);
                    None
                }
                Err(reason) => {
                    checks
                        .warnings
                        .insert(format!("version: {reason}; there is no version"));
                    None
                }
            }
        });

        // The files that are there already.
        let mut tree = Tree::default();
        let mut out = Vec::new();
        if let Some(version) = version {
            let name: Vec<String> = new_version::PATH
                .split('/')
                .skip(1)
                .map(str::to_owned)
                .collect();
            // The label is what a second source of this file reads.
            let label = "the version file of `App::version`";
            tree.add(&name, label, Source::File, &mut checks.problems);
            out.push((name, Content::Bytes(version.into_bytes())));
        }
        let public = files::walk(&self.public_dir, &mut checks.problems);
        if !public.is_empty() && self.site.as_ref().is_some_and(|site| !site.indexable) {
            checks.warnings.insert(
                "the site is not indexable, but the files of `public/` cannot say so; \
                 set `x-robots-tag` at the host"
                    .to_owned(),
            );
        }
        let public_paths: Vec<String> = public
            .iter()
            .map(|(name, _)| format!("/{}", name.join("/")))
            .collect();
        let package_files = hash.as_ref().map_or_else(Vec::new, |hash| {
            let mut found = files::walk(&self.package_dir.join(hash), &mut checks.problems);
            for (name, _) in &mut found {
                name.splice(0..0, ["_weave".to_owned(), hash.clone()]);
            }
            found
        });
        for (name, source) in public.into_iter().chain(package_files) {
            let label = format!("/{}", name.join("/"));
            tree.add(&name, &label, Source::File, &mut checks.problems);
            out.push((name, Content::Copy(source)));
        }

        let url_prefix = if self.nest_base_path {
            prefix.as_str()
        } else {
            ""
        };
        let mut jobs = pages::jobs(&self, url_prefix, &mut checks.problems).await;
        jobs.push(Job {
            label: "/404.html".to_owned(),
            url: base_path::join(url_prefix, NOT_FOUND_ROUTE),
            file: vec!["404.html".to_owned()],
            kind: Kind::NotFound,
        });
        let site_files = self
            .site
            .as_ref()
            .map_or_else(Vec::new, |site| site.files());
        let site_files = site_files.into_iter().chain(manifest.then_some(MANIFEST));
        jobs.extend(site_files.map(|name| Job {
            label: format!("/{name}"),
            url: base_path::join(url_prefix, &format!("/{name}")),
            file: vec![name.to_owned()],
            kind: Kind::SiteFile,
        }));
        for job in &jobs {
            tree.add(&job.file, &job.label, Source::Page, &mut checks.problems);
        }

        // The sitemap lists only these.
        let written = Arc::new(Written::new(
            jobs.iter()
                .filter(|job| job.kind == Kind::Page)
                .map(|job| job.label.clone())
                .chain(public_paths),
        ));
        let public_dir = self.public_dir.clone();
        let router = self.router(Some(Arc::clone(&written)));
        let answers: Vec<(Job, Result<Answer, String>, Log)> = stream::iter(jobs)
            .map(|job| {
                let router = router.clone();
                async move {
                    let assets = Log::default();
                    let answer = get(router, job.url.clone(), assets.clone()).await;
                    (job, answer, assets)
                }
            })
            .buffered(AT_ONCE)
            .collect()
            .await;
        // Each hashed name that `asset` gave, with the first page that asked.
        let mut named = BTreeMap::new();
        for (job, answer, assets) in answers {
            for used in assets.take() {
                match used {
                    Use::File { name, file, hash } => {
                        named
                            .entry(name)
                            .or_insert_with(|| (file, hash, job.label.clone()));
                    }
                    Use::Missing(path) => checks.problem(
                        &job.label,
                        format_args!(
                            "the asset {} is not a file of the public folder, or it cannot be read",
                            path.escape_debug()
                        ),
                    ),
                }
            }
            match answer {
                Ok(answer) => {
                    if let Some(body) = checks.page(&job, answer) {
                        out.push((job.file, Content::Bytes(body)));
                    }
                }
                Err(text) => checks.problem(&job.label, text),
            }
        }
        for (hashed, (file, hash, label)) in named {
            // The bytes that are written are the ones that are hashed.
            let bytes = assets::public_path(&public_dir, &file).and_then(|path| {
                let bytes = std::fs::read(path).ok()?;
                (assets::content_hash(&bytes) == hash).then_some(bytes)
            });
            let Some(bytes) = bytes else {
                checks.problem(
                    &label,
                    format_args!(
                        "the file /{} changed during the export",
                        file.escape_debug()
                    ),
                );
                continue;
            };
            let name: Vec<String> = hashed.split('/').map(str::to_owned).collect();
            tree.add(
                &name,
                &format!("/{hashed}"),
                Source::File,
                &mut checks.problems,
            );
            out.push((name, Content::Bytes(bytes)));
        }
        for path in written.left_out() {
            checks.warnings.insert(format!(
                "/sitemap.xml: {} is not written, so the sitemap leaves it out",
                path.escape_debug()
            ));
        }
        for warning in &checks.warnings {
            eprintln!("weave: export: warning: {warning}");
        }
        if checks.problems.is_empty() {
            Ok(out)
        } else {
            Err(checks.problems)
        }
    }
}
