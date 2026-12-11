//! The public identity of a site.

use std::fmt;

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
        })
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

    /// The complete URL of a path of this site.
    pub(crate) fn url(&self, path: &str) -> String {
        format!("{}{}", self.base_url, url::encode(path))
    }
}
