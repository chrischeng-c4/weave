//! `/sitemap.xml`: the pages that a search engine should know.

use std::collections::{HashMap, HashSet};
use std::fmt::{Display, Write};
use std::future::Future;
use std::panic::AssertUnwindSafe;
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use axum::http::StatusCode;
use axum::http::header::CONTENT_TYPE;
use axum::response::{IntoResponse, Response};
use futures_util::FutureExt;

use crate::site::Site;
use crate::url;

/// The limits of one sitemap file, from the sitemap protocol.
const MAX_URLS: usize = 50_000;
const MAX_BYTES: usize = 52_428_800;
/// A longer URL is not allowed in a sitemap.
const MAX_URL: usize = 2_048;

const XML: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n";
const OPEN: &str = "<urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\" \
                    xmlns:xhtml=\"http://www.w3.org/1999/xhtml\">\n";
const CLOSE: &str = "</urlset>\n";

type Entries = Pin<Box<dyn Future<Output = Result<Vec<SitemapEntry>, String>> + Send>>;
type Provider = Arc<dyn Fn() -> Entries + Send + Sync>;

/// One URL of the sitemap.
#[derive(Clone)]
pub struct SitemapEntry {
    path: String,
    last_modified: Option<String>,
    alternates: Vec<(String, String)>,
}

impl SitemapEntry {
    /// The page at `path`, for example `/blog/first`.
    pub fn new(path: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            last_modified: None,
            alternates: Vec::new(),
        }
    }

    /// The day of the last change, as a W3C date such as `2026-01-31`.
    #[must_use]
    pub fn lastmod(mut self, date: impl Into<String>) -> Self {
        self.last_modified = Some(date.into());
        self
    }

    /// The same content in another language: a path of this site or a complete
    /// URL. The entry of each language lists every language, its own too.
    #[must_use]
    pub fn alternate(mut self, language: impl Into<String>, url: impl Into<String>) -> Self {
        self.alternates.push((language.into(), url.into()));
        self
    }
}

/// An index of sitemap files, for a site that has more than one. Its URLs are
/// complete `http` or `https` URLs. A URL that is not complete is not written,
/// and the standard error stream says so.
///
/// `/sitemap.xml` of a large [`Sitemap`] is written with it. An app can also
/// serve it itself, for example with [`crate::App::merge`]: an `IntoResponse`
/// answer gives `application/xml`.
///
/// ```
/// let index = weave::SitemapIndex::new()
///     .sitemap("https://example.com/sitemap-posts.xml")
///     .sitemap_with_lastmod("https://example.com/sitemap-pages.xml", "2026-01-31");
/// let xml = index.to_xml();
/// ```
#[derive(Clone, Default)]
pub struct SitemapIndex {
    sitemaps: Vec<(String, Option<String>)>,
}

impl SitemapIndex {
    /// An index without files. Its XML has no `<sitemap>` element.
    pub fn new() -> Self {
        Self::default()
    }

    /// The sitemap file at `location`, a complete `http` or `https` URL.
    #[must_use]
    pub fn sitemap(self, location: impl Into<String>) -> Self {
        self.add(location.into(), None)
    }

    /// The sitemap file at `location`, with the day of its last change, as a
    /// W3C date such as `2026-01-31`.
    #[must_use]
    pub fn sitemap_with_lastmod(
        self,
        location: impl Into<String>,
        date: impl Into<String>,
    ) -> Self {
        self.add(location.into(), Some(date.into()))
    }

    fn add(mut self, location: String, lastmod: Option<String>) -> Self {
        if !url::is_web(&location) {
            eprintln!(
                "weave: sitemap index: the URL {location:?} is not written. \
                 It must be a complete http or https URL"
            );
            return self;
        }
        // A date with a control character is not written, but the file is.
        let lastmod = lastmod.filter(|date| {
            let plain = !date.contains(|c: char| c.is_control());
            if !plain {
                eprintln!(
                    "weave: sitemap index: the lastmod {date:?} of {location:?} is not written. \
                     A date cannot hold a control character"
                );
            }
            plain
        });
        self.sitemaps.push((url::encode(&location), lastmod));
        self
    }

    /// The XML of the index, with the XML declaration. Each URL is percent-encoded
    /// once, as [`crate::Metadata::canonical`] does, and then escaped for XML.
    /// A date is escaped for XML.
    pub fn to_xml(&self) -> String {
        let mut body =
            format!("{XML}<sitemapindex xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">\n");
        for (location, lastmod) in &self.sitemaps {
            let _ = write!(body, "<sitemap><loc>{}</loc>", escape(location));
            if let Some(date) = lastmod {
                let _ = write!(body, "<lastmod>{}</lastmod>", escape(date));
            }
            body.push_str("</sitemap>\n");
        }
        body.push_str("</sitemapindex>\n");
        body
    }
}

impl IntoResponse for SitemapIndex {
    fn into_response(self) -> Response {
        let kind = [(CONTENT_TYPE, "application/xml; charset=utf-8")];
        (kind, self.to_xml()).into_response()
    }
}

/// What `/sitemap.xml` lists. Give it to [`Site::sitemap`].
///
/// Above 50,000 URLs or 50 MB, `/sitemap.xml` is an index and the URLs are in
/// `/sitemap.xml?page=1` and the pages after it.
///
/// ```
/// use weave::{Sitemap, SitemapEntry};
///
/// async fn posts() -> Result<Vec<SitemapEntry>, String> {
///     Ok(vec![SitemapEntry::new("/blog/first").lastmod("2026-01-31")])
/// }
///
/// let sitemap = Sitemap::new()
///     .static_pages()
///     .exclude(&["/search"])
///     .entries(posts);
/// ```
#[derive(Clone, Default)]
pub struct Sitemap {
    static_pages: bool,
    excluded: Vec<String>,
    providers: Vec<Provider>,
}

impl Sitemap {
    /// A sitemap without URLs.
    pub fn new() -> Self {
        Self::default()
    }

    /// Lists every page of the app whose path has no parameter. Use
    /// [`Sitemap::exclude`] for the ones that a search engine must not list.
    #[must_use]
    pub fn static_pages(mut self) -> Self {
        self.static_pages = true;
        self
    }

    /// Leaves these paths out, from the static pages and from the entries.
    #[must_use]
    pub fn exclude(mut self, paths: &[&str]) -> Self {
        self.excluded
            .extend(paths.iter().map(|path| (*path).to_owned()));
        self
    }

    /// Adds the URLs that a function returns, for example one for each post.
    /// It runs for each request of the sitemap, so keep the data in a cache
    /// when it is expensive. An error gives status 500; the message goes to
    /// the standard error stream. An entry replaces a static page of the same
    /// path. [`crate::App::timeout`] limits the time of all functions together.
    #[must_use]
    pub fn entries<H, F, E>(mut self, entries: H) -> Self
    where
        H: Fn() -> F + Send + Sync + 'static,
        F: Future<Output = Result<Vec<SitemapEntry>, E>> + Send + 'static,
        E: Display,
    {
        self.providers.push(Arc::new(move || {
            let future = entries();
            Box::pin(async move { future.await.map_err(|error| error.to_string()) })
        }));
        self
    }

    /// The static pages, then the entries, without a path two times. With
    /// `written`, only what a static export writes.
    async fn collect(
        &self,
        pages: &[String],
        written: Option<&Written>,
    ) -> Result<Vec<SitemapEntry>, String> {
        let mut found: Vec<SitemapEntry> = Vec::new();
        let mut places: HashMap<String, usize> = HashMap::new();
        let mut add = |entry: SitemapEntry| match places.get(&url::encode(&entry.path)) {
            Some(&place) => found[place] = entry,
            None => {
                places.insert(url::encode(&entry.path), found.len());
                found.push(entry);
            }
        };
        if self.static_pages {
            pages
                .iter()
                .filter(|path| written.is_none_or(|written| written.has(path)))
                .map(SitemapEntry::new)
                .for_each(&mut add);
        }
        for provider in &self.providers {
            let entries = AssertUnwindSafe(async { provider().await })
                .catch_unwind()
                .await
                .map_err(|_| "a function for the entries panicked".to_owned())??;
            for entry in entries {
                match written {
                    Some(written) if !written.has(&entry.path) => written.leave_out(entry.path),
                    _ => add(entry),
                }
            }
        }
        let excluded: Vec<String> = self.excluded.iter().map(|path| url::encode(path)).collect();
        found.retain(|entry| !excluded.contains(&url::encode(&entry.path)));
        Ok(found)
    }

    /// The answer for `/sitemap.xml`, with the value of `?page=` if it is there.
    pub(crate) async fn respond(
        &self,
        site: &Site,
        pages: &[String],
        page: Option<&str>,
        limit: Option<Duration>,
        prefix: &str,
        written: Option<&Written>,
    ) -> Response {
        let collected = match limit {
            Some(limit) => tokio::time::timeout(limit, self.collect(pages, written))
                .await
                .unwrap_or_else(|_| Err("the entries did not finish in time".to_owned())),
            None => self.collect(pages, written).await,
        };
        let entries = match collected {
            Ok(entries) => entries,
            Err(error) => {
                eprintln!("weave: /sitemap.xml: {error}");
                return StatusCode::INTERNAL_SERVER_ERROR.into_response();
            }
        };
        let blocks = entries
            .iter()
            .filter_map(|entry| block(site, prefix, entry));
        let mut files = split(blocks, MAX_URLS, MAX_BYTES);
        let body = match page {
            Some(page) => {
                let place = page.parse::<usize>().ok().and_then(|n| n.checked_sub(1));
                match place.filter(|&place| place < files.len()) {
                    Some(place) => files.swap_remove(place),
                    None => return StatusCode::NOT_FOUND.into_response(),
                }
            }
            None if files.len() == 1 => files.swap_remove(0),
            None => index(site, prefix, files.len()),
        };
        ([(CONTENT_TYPE, "application/xml; charset=utf-8")], body).into_response()
    }
}

/// The paths that a static export writes, and the entries that it left out.
pub(crate) struct Written {
    paths: HashSet<String>,
    left_out: Mutex<Vec<String>>,
}

impl Written {
    pub(crate) fn new(paths: impl IntoIterator<Item = String>) -> Self {
        Self {
            paths: paths.into_iter().map(|path| url::encode(&path)).collect(),
            left_out: Mutex::default(),
        }
    }

    fn has(&self, path: &str) -> bool {
        self.paths.contains(&url::encode(path))
    }

    fn leave_out(&self, path: String) {
        self.left_out
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(path);
    }

    pub(crate) fn left_out(&self) -> Vec<String> {
        self.left_out
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

/// The `<url>` element of one entry. An entry that cannot be in a sitemap is
/// reported and left out.
fn block(site: &Site, prefix: &str, entry: &SitemapEntry) -> Option<String> {
    let location = url::is_path(&entry.path).then(|| site.url_with_base(prefix, &entry.path));
    let Some(location) = location.filter(|location| location.len() < MAX_URL) else {
        eprintln!(
            "weave: /sitemap.xml: {:?} is not written. It must be a path of this site, \
             and its URL must be shorter than {MAX_URL} characters",
            entry.path
        );
        return None;
    };
    let mut block = format!("<url><loc>{}</loc>", escape(&location));
    if let Some(date) = &entry.last_modified {
        let _ = write!(block, "<lastmod>{}</lastmod>", escape(date));
    }
    for (language, target) in &entry.alternates {
        let target = if url::is_path(target) {
            site.url_with_base(prefix, target)
        } else if url::is_web(target) {
            url::encode(target)
        } else {
            eprintln!("weave: /sitemap.xml: the alternate URL {target:?} is not written");
            continue;
        };
        let _ = write!(
            block,
            "<xhtml:link rel=\"alternate\" hreflang=\"{}\" href=\"{}\"/>",
            escape(language),
            escape(&target)
        );
    }
    block.push_str("</url>\n");
    Some(block)
}

/// Puts the blocks into files that stay within both limits. There is at least
/// one file, also without blocks.
fn split(blocks: impl Iterator<Item = String>, max_urls: usize, max_bytes: usize) -> Vec<String> {
    let start = || format!("{XML}{OPEN}");
    let mut files = Vec::new();
    let mut file = start();
    let mut urls = 0;
    for block in blocks {
        let full = urls == max_urls || file.len() + block.len() + CLOSE.len() > max_bytes;
        if full && urls > 0 {
            file.push_str(CLOSE);
            files.push(std::mem::replace(&mut file, start()));
            urls = 0;
        }
        file.push_str(&block);
        urls += 1;
    }
    file.push_str(CLOSE);
    files.push(file);
    files
}

/// The index of a sitemap with `files` pages.
fn index(site: &Site, prefix: &str, files: usize) -> String {
    let mut index = SitemapIndex::new();
    for page in 1..=files {
        index = index.sitemap(site.url_with_base(prefix, &format!("/sitemap.xml?page={page}")));
    }
    index.to_xml()
}

#[cfg(test)]
mod tests {
    use super::{CLOSE, OPEN, XML, split};

    #[test]
    fn a_file_stays_within_the_byte_limit() {
        let blocks = || ["aaaa", "bbbb", "cccc"].into_iter().map(str::to_owned);
        let empty = XML.len() + OPEN.len() + CLOSE.len();
        let files = split(blocks(), 10, empty + 8);
        assert_eq!(files.len(), 2);
        assert!(files.iter().all(|file| file.len() <= empty + 8));
        assert_eq!(files[0], format!("{XML}{OPEN}aaaabbbb{CLOSE}"));
        assert_eq!(files[1], format!("{XML}{OPEN}cccc{CLOSE}"));
        // A block above the limit still gets a file, and no file is empty.
        assert_eq!(split(blocks(), 10, 1).len(), 3);
        assert_eq!(split(std::iter::empty(), 10, 1).len(), 1);
    }
}
