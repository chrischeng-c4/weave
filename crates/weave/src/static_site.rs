//! What a static export holds: see ADR 0021.

use std::fmt::Display;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

type Paths = Pin<Box<dyn Future<Output = Result<Vec<String>, String>> + Send>>;
pub(crate) type Provider = Arc<dyn Fn() -> Paths + Send + Sync>;

/// The settings of the static export. Give it to [`crate::App::static_site`].
///
/// Each page route without a parameter is exported. A route with a parameter
/// needs a path of [`StaticSite::entries`] or an [`StaticSite::exclude`].
///
/// ```
/// use weave::StaticSite;
///
/// async fn posts() -> Result<Vec<String>, String> {
///     Ok(vec!["/blog/first".to_owned()])
/// }
///
/// let site = StaticSite::new()
///     .entries(posts)
///     .exclude(&["/search", "/admin/{id}"]);
/// ```
#[derive(Clone, Default)]
pub struct StaticSite {
    pub(crate) providers: Vec<Provider>,
    pub(crate) excluded: Vec<String>,
    pub(crate) html_files: bool,
}

impl StaticSite {
    /// Every page without a parameter, and no more.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds the paths of pages with a parameter, for example `/blog/first`. A
    /// path is text or percent-encoded. An error stops the export.
    #[must_use]
    pub fn entries<H, F, E>(mut self, entries: H) -> Self
    where
        H: Fn() -> F + Send + Sync + 'static,
        F: Future<Output = Result<Vec<String>, E>> + Send + 'static,
        E: Display,
    {
        self.providers.push(Arc::new(move || {
            let future = entries();
            Box::pin(async move { future.await.map_err(|error| error.to_string()) })
        }));
        self
    }

    /// Leaves out a path, or all pages of the pattern of a route, for example
    /// `/admin/{id}`. A value that matches nothing is an error.
    #[must_use]
    pub fn exclude(mut self, paths: &[&str]) -> Self {
        self.excluded
            .extend(paths.iter().map(|path| (*path).to_owned()));
        self
    }

    /// Writes `about.html` for `/about`, not `about/index.html`.
    #[must_use]
    pub fn html_files(mut self) -> Self {
        self.html_files = true;
        self
    }
}
