//! The metadata of a page: what a search engine and a share card read.

use weave_view::{View, el};

use crate::site::Site;
use crate::url;

/// The metadata of one page. [`crate::PageResult::meta`] adds it.
///
/// weave writes it into the `<head>` of the document: the `<title>`, the
/// description, the canonical URL, the language links, the Open Graph tags and
/// the Twitter card. An element that the page writes itself with
/// [`crate::Head`] wins over the same element of the metadata.
///
/// A URL is a path of this site, which weave completes with the URL of
/// [`Site`], or a complete `http` or `https` URL. Without a `Site`, weave does
/// not write a path and says so on the standard error stream.
///
/// ```
/// use weave::{Metadata, PageResult, view};
///
/// let page = view! { <h1>"Taipei"</h1> };
/// let result = PageResult::from(page).meta(
///     Metadata::new("Taipei")
///         .description("Where to stay in Taipei.")
///         .canonical("/taipei")
///         .alternate("zh-Hant", "/zh/taipei"),
/// );
/// ```
#[derive(Clone)]
pub struct Metadata {
    title: String,
    title_template: Option<String>,
    description: Option<String>,
    canonical: Option<String>,
    alternates: Vec<(String, String)>,
    image: Option<String>,
    image_size: Option<(u32, u32)>,
    image_alt: Option<String>,
    locale: Option<String>,
    locale_alternates: Vec<String>,
    noindex: bool,
    nofollow: bool,
    json_ld: Vec<String>,
    verifications: Vec<(String, String)>,
}

impl Metadata {
    /// Metadata with the title of the page, without the name of the site.
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            title_template: None,
            description: None,
            canonical: None,
            alternates: Vec::new(),
            image: None,
            image_size: None,
            image_alt: None,
            locale: None,
            locale_alternates: Vec::new(),
            noindex: false,
            nofollow: false,
            json_ld: Vec::new(),
            verifications: Vec::new(),
        }
    }

    /// Replaces the title form of [`Site::title_template`] for this page, for
    /// example for a site whose name differs between languages.
    #[must_use]
    pub fn title_template(mut self, template: impl Into<String>) -> Self {
        self.title_template = Some(template.into());
        self
    }

    /// One or two sentences about the page.
    #[must_use]
    pub fn description(mut self, text: impl Into<String>) -> Self {
        self.description = Some(text.into());
        self
    }

    /// The one URL of this content. It is also the `og:url`.
    #[must_use]
    pub fn canonical(mut self, url: impl Into<String>) -> Self {
        self.canonical = Some(url.into());
        self
    }

    /// The same content in another language, for example `en` or `x-default`.
    /// List every language of the page, and the language of the page itself.
    #[must_use]
    pub fn alternate(mut self, language: impl Into<String>, url: impl Into<String>) -> Self {
        self.alternates.push((language.into(), url.into()));
        self
    }

    /// The picture of a share card.
    #[must_use]
    pub fn image(mut self, url: impl Into<String>) -> Self {
        self.image = Some(url.into());
        self
    }

    /// The width and the height of the picture, in pixels. Weave writes them
    /// with the [`Metadata::image`] of the page.
    #[must_use]
    pub fn image_size(mut self, width: u32, height: u32) -> Self {
        self.image_size = Some((width, height));
        self
    }

    /// The text that describes the picture. Weave writes it with the
    /// [`Metadata::image`] of the page.
    #[must_use]
    pub fn image_alt(mut self, text: impl Into<String>) -> Self {
        self.image_alt = Some(text.into());
        self
    }

    /// The language and the region of the page, for example `zh_TW`. It is
    /// the `og:locale`. An empty value is ignored.
    #[must_use]
    pub fn locale(mut self, locale: impl Into<String>) -> Self {
        let locale = locale.into();
        if !locale.trim().is_empty() {
            self.locale = Some(locale);
        }
        self
    }

    /// Another language and region of the same page, for example `en_US`. It
    /// is an `og:locale:alternate`. Call it for each one. An empty value is
    /// ignored.
    #[must_use]
    pub fn locale_alternate(mut self, locale: impl Into<String>) -> Self {
        let locale = locale.into();
        if !locale.trim().is_empty() {
            self.locale_alternates.push(locale);
        }
        self
    }

    /// Asks search engines not to list this page.
    #[must_use]
    pub fn noindex(mut self) -> Self {
        self.noindex = true;
        self
    }

    /// Asks search engines not to follow the links of this page.
    #[must_use]
    pub fn nofollow(mut self) -> Self {
        self.nofollow = true;
        self
    }

    /// Adds a JSON-LD structured data block (`<script type="application/ld+json">`).
    ///
    /// `<` characters are escaped to `\u003c` so `</script>` injection is
    /// impossible while preserving valid JSON. Multiple calls are emitted in order.
    /// The escape is [`escape_json_ld`].
    #[must_use]
    pub fn json_ld(mut self, json: impl Into<String>) -> Self {
        self.json_ld.push(json.into());
        self
    }

    /// Adds a site verification meta tag (`<meta name="{name}" content="{token}">`).
    ///
    /// Empty or whitespace-only names or tokens are ignored.
    #[must_use]
    pub fn verification(mut self, name: impl Into<String>, token: impl Into<String>) -> Self {
        let name = name.into();
        let token = token.into();
        if !name.trim().is_empty() && !token.trim().is_empty() {
            self.verifications.push((name, token));
        }
        self
    }

    /// The elements for the `<head>` of the page at `path`.
    pub(crate) fn head(&self, site: Option<&Site>, base_path: &str, path: &str) -> Vec<View> {
        let template = self
            .title_template
            .as_deref()
            .or_else(|| site?.title_template.as_deref());
        let title = template.map_or_else(
            || self.title.clone(),
            |template| template.replace("%s", &self.title),
        );
        let complete = |value: &str| {
            let complete = if url::is_path(value) {
                site.map(|site| site.url_with_base(base_path, value))
            } else {
                url::is_web(value).then(|| url::encode(value))
            };
            if complete.is_none() {
                eprintln!(
                    "weave: {path}: the metadata URL {value:?} is not written. \
                     Give a path and set `App::site`, or give a complete URL"
                );
            }
            complete
        };
        let canonical = self.canonical.as_deref().and_then(complete);
        let image = self.image.as_deref().and_then(complete);

        let mut head: Vec<View> = vec![el("title").child(title).into()];
        let mut meta = |kind: &'static str, name: &'static str, content: String| {
            head.push(el("meta").attr(kind, name).attr("content", content).into());
        };
        if let Some(description) = &self.description {
            meta("name", "description", description.clone());
        }
        let robots: Vec<&str> = [(self.noindex, "noindex"), (self.nofollow, "nofollow")]
            .into_iter()
            .filter_map(|(on, rule)| on.then_some(rule))
            .collect();
        if !robots.is_empty() {
            meta("name", "robots", robots.join(", "));
        }
        meta("property", "og:title", self.title.clone());
        if let Some(description) = &self.description {
            meta("property", "og:description", description.clone());
        }
        meta("property", "og:type", "website".to_owned());
        if let Some(locale) = &self.locale {
            meta("property", "og:locale", locale.clone());
        }
        for locale in &self.locale_alternates {
            meta("property", "og:locale:alternate", locale.clone());
        }
        if let Some(canonical) = &canonical {
            meta("property", "og:url", canonical.clone());
        }
        if let Some(name) = site.and_then(|site| site.name.as_ref()) {
            meta("property", "og:site_name", name.clone());
        }
        let card = if image.is_some() {
            "summary_large_image"
        } else {
            "summary"
        };
        if let Some(image) = image {
            meta("property", "og:image", image);
            if let Some((width, height)) = self.image_size {
                meta("property", "og:image:width", width.to_string());
                meta("property", "og:image:height", height.to_string());
            }
            if let Some(alt) = &self.image_alt {
                meta("property", "og:image:alt", alt.clone());
            }
        }
        meta("name", "twitter:card", card.to_owned());

        if let Some(canonical) = canonical {
            let link = el("link").attr("rel", "canonical");
            head.push(link.attr("href", canonical).into());
        }
        for (language, url) in &self.alternates {
            if let Some(url) = complete(url) {
                let link = el("link")
                    .attr("rel", "alternate")
                    .attr("hreflang", language.clone());
                head.push(link.attr("href", url).into());
            }
        }
        for (name, token) in &self.verifications {
            head.push(
                el("meta")
                    .attr("name", name.clone())
                    .attr("content", token.clone())
                    .into(),
            );
        }
        for json in &self.json_ld {
            let escaped = escape_json_ld(json);
            head.push(
                el("script")
                    .attr("type", "application/ld+json")
                    .child(escaped)
                    .into(),
            );
        }
        head
    }
}

/// Escapes a JSON text for the text of a `<script type="application/ld+json">`
/// element: each `<` becomes `\u003c`, so the text cannot close the script.
/// The JSON stays valid, because `<` is only allowed inside a string. Use it
/// for any JSON-LD that an app builds itself; [`Metadata::json_ld`] uses it too.
pub fn escape_json_ld(json: &str) -> String {
    json.replace('<', "\\u003c")
}
