//! The public identity of a site.

use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::extract::Query;
use axum::http::header::CONTENT_TYPE;
use axum::routing::get;

use crate::base_path;
use crate::robots::Robots;
use crate::sitemap::{Sitemap, Written};
use crate::url;

/// The public URL of a site and the settings that search engines see.
///
/// Give it to [`crate::App::site`]. weave takes the public URL only from here.
/// It does not use the `host` header of a request: a request can name any host.
///
/// ```
/// let site = weave::Site::new("https://example.com")?
///     .name("Example")
///     .title_template("%s | Example");
/// # Ok::<(), weave::SiteError>(())
/// ```
#[derive(Clone)]
pub struct Site {
    base_url: String,
    pub(crate) name: Option<String>,
    pub(crate) title_template: Option<String>,
    pub(crate) indexable: bool,
    sitemap: Option<Sitemap>,
    robots: Option<Robots>,
}

/// The value for [`Site::new`] is not the origin of a website.
#[derive(Debug)]
pub struct SiteError(String);

impl fmt::Display for SiteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "the site URL {:?} is not an origin such as `https://example.com`",
            self.0
        )
    }
}

impl std::error::Error for SiteError {}

impl Site {
    /// A site at `base_url`: `http` or `https`, a host and an optional port.
    /// A `/` at the end is allowed. A path, a query, a fragment or a user name
    /// is an error. Write a host name outside ASCII in its `xn--` form.
    pub fn new(base_url: &str) -> Result<Self, SiteError> {
        let origin = base_url.strip_suffix('/').unwrap_or(base_url);
        let valid = url::after_scheme(origin).is_some_and(|host| {
            !host.is_empty()
                && !host.starts_with(':')
                && host
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "-._:[]".contains(c))
        });
        if !valid {
            return Err(SiteError(base_url.to_owned()));
        }
        Ok(Self {
            base_url: origin.to_owned(),
            name: None,
            title_template: None,
            indexable: true,
            sitemap: None,
            robots: None,
        })
    }

    /// The origin of the site, without a `/` at the end.
    pub(crate) fn origin(&self) -> &str {
        &self.base_url
    }

    /// The name of the site, for `og:site_name`.
    #[must_use]
    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// The form of the `<title>` of a page with [`crate::Metadata`]. `%s` is
    /// the title of the page, for example `%s | Example`.
    #[must_use]
    pub fn title_template(mut self, template: impl Into<String>) -> Self {
        self.title_template = Some(template.into());
        self
    }

    /// Whether search engines may list the site. It is `true` at the start.
    ///
    /// With `false`, every response has `x-robots-tag: noindex, nofollow`,
    /// also a static file and a route of [`crate::App::merge`]. A crawler can
    /// still read the pages: it must, to see that it may not list them.
    #[must_use]
    pub fn indexable(mut self, indexable: bool) -> Self {
        self.indexable = indexable;
        self
    }

    /// Serves `/sitemap.xml`: see [`Sitemap`].
    #[must_use]
    pub fn sitemap(mut self, sitemap: Sitemap) -> Self {
        self.sitemap = Some(sitemap);
        self
    }

    /// Serves `/robots.txt`: see [`Robots`]. When the site has a sitemap, the
    /// file names it. Without this, a `robots.txt` in the folder of the static
    /// files is served as it is.
    #[must_use]
    pub fn robots(mut self, robots: Robots) -> Self {
        self.robots = Some(robots);
        self
    }

    /// The files that [`Site::router`] serves.
    pub(crate) fn files(&self) -> Vec<&'static str> {
        [
            ("sitemap.xml", self.sitemap.is_some()),
            ("robots.txt", self.robots.is_some()),
        ]
        .into_iter()
        .filter_map(|(name, has)| has.then_some(name))
        .collect()
    }

    /// The routes of the files above. `pages` are the paths of the app that
    /// have no parameter. `limit` is the time limit of the app.
    pub(crate) fn router(
        &self,
        pages: Vec<String>,
        limit: Option<Duration>,
        prefix: &str,
        written: Option<Arc<Written>>,
    ) -> Router {
        let mut router = Router::new();
        if let Some(sitemap) = self.sitemap.clone() {
            let site = Arc::new(self.clone());
            let sitemap = Arc::new(sitemap);
            let pages: Arc<[String]> = pages.into();
            let prefix: Arc<str> = prefix.into();
            let answer = move |Query(query): Query<HashMap<String, String>>| {
                let (site, sitemap) = (Arc::clone(&site), Arc::clone(&sitemap));
                let (pages, prefix) = (Arc::clone(&pages), Arc::clone(&prefix));
                let written = written.clone();
                async move {
                    let page = query.get("page").map(String::as_str);
                    let written = written.as_deref();
                    sitemap
                        .respond(&site, &pages, page, limit, &prefix, written)
                        .await
                }
            };
            router = router.route("/sitemap.xml", get(answer));
        }
        if let Some(robots) = &self.robots {
            let sitemap = self
                .sitemap
                .as_ref()
                .map(|_| self.url_with_base(prefix, "/sitemap.xml"));
            let text: Arc<str> = robots.text(sitemap.as_deref()).into();
            let answer = move || {
                let text = Arc::clone(&text);
                async move {
                    let kind = [(CONTENT_TYPE, "text/plain; charset=utf-8")];
                    (kind, text.to_string())
                }
            };
            router = router.route("/robots.txt", get(answer));
        }
        router
    }

    /// The complete URL of a path of this site, including `prefix` when set.
    pub(crate) fn url_with_base(&self, prefix: &str, path: &str) -> String {
        format!(
            "{}{}",
            self.base_url,
            url::encode(&base_path::join(prefix, path))
        )
    }
}
