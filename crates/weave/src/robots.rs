//! `/robots.txt`: what a crawler may fetch.

use std::fmt::Write;

use crate::url;

/// The rules of `/robots.txt` for every crawler. Give it to
/// [`crate::Site::robots`].
///
/// A rule stops a crawler from fetching a path. It does not remove the URL from
/// search results: for that, the crawler must fetch the page and see
/// [`crate::Metadata::noindex`].
///
/// ```
/// let robots = weave::Robots::new().disallow("/search").allow("/search/help");
/// ```
#[derive(Clone, Default)]
pub struct Robots {
    rules: Vec<(&'static str, String)>,
}

impl Robots {
    /// No rules: a crawler may fetch everything.
    pub fn new() -> Self {
        Self::default()
    }

    /// Allows the paths that start with `path`. `*` stands for any text.
    #[must_use]
    pub fn allow(self, path: &str) -> Self {
        self.rule("Allow", path)
    }

    /// Forbids the paths that start with `path`. `*` stands for any text.
    #[must_use]
    pub fn disallow(self, path: &str) -> Self {
        self.rule("Disallow", path)
    }

    fn rule(mut self, kind: &'static str, path: &str) -> Self {
        // A line break would add a line, and `#` starts a comment.
        if path.contains(|c: char| c == '#' || c.is_control()) {
            eprintln!("weave: robots.txt: the rule {kind} {path:?} is not written");
        } else {
            self.rules.push((kind, url::encode(path)));
        }
        self
    }

    /// The file, with the URL of the sitemap when the site has one.
    pub(crate) fn text(&self, sitemap: Option<&str>) -> String {
        let mut text = "User-agent: *\n".to_owned();
        for (kind, path) in &self.rules {
            let _ = writeln!(text, "{kind}: {path}");
        }
        if self.rules.is_empty() {
            text.push_str("Disallow:\n");
        }
        if let Some(sitemap) = sitemap {
            let _ = writeln!(text, "\nSitemap: {sitemap}");
        }
        text
    }
}
