//! What a page function receives and returns.

use std::collections::HashMap;
use std::fmt::Display;

use axum::http::{HeaderMap, HeaderName, HeaderValue};
use weave_view::{Element, View};

/// The request that a page function receives.
#[derive(Clone)]
pub struct PageRequest {
    pub(crate) path: String,
    pub(crate) params: HashMap<String, String>,
    pub(crate) query: HashMap<String, String>,
    pub(crate) headers: HeaderMap,
}

impl PageRequest {
    /// The path of the URL, for example `/blog/first`.
    pub fn path(&self) -> &str {
        &self.path
    }

    /// The value of a path parameter. For the route file `blog/[slug].rs`, the name is `slug`.
    pub fn param(&self, name: &str) -> Option<&str> {
        self.params.get(name).map(String::as_str)
    }

    /// The value of a query parameter. If the name occurs more than once, this is the last value.
    pub fn query(&self, name: &str) -> Option<&str> {
        self.query.get(name).map(String::as_str)
    }

    /// The value of a request header, if it is valid text.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name)?.to_str().ok()
    }
}

/// What a page function returns.
pub enum PageResult {
    /// Render this view inside the layout. The status is 200.
    View(View),
    /// Send the browser to another URL. The status is 303.
    Redirect(String),
    /// The page does not exist. The status is 404.
    NotFound,
    /// The page failed. The status is 500. The server writes the message to
    /// the standard error stream and does not send it to the browser.
    Error(String),
    /// A result with response headers. [`PageResult::header`] makes it.
    With(Box<PageResult>, HeaderMap),
}

/// A [`PageResult`] without its headers.
pub(crate) enum Outcome {
    View(View),
    Redirect(String),
    NotFound,
    Error(String),
}

impl PageResult {
    /// Adds a header to the response of the page, for example
    /// `PageResult::from(view).header("cache-control", "no-store")`.
    ///
    /// Call it again for another header. A second call with the same name
    /// adds a second header, so it works for `set-cookie`. A header of the
    /// page replaces a header of the same name that the server sets.
    ///
    /// The response for a view, for a redirect and for the 404 page has the
    /// headers. A static file and the error page do not have them. A name or
    /// a value that is not valid in HTTP makes the result an error.
    #[must_use]
    pub fn header(self, name: &str, value: &str) -> Self {
        let (Ok(header), Ok(content)) = (HeaderName::try_from(name), HeaderValue::try_from(value))
        else {
            return PageResult::Error(format!(
                "the response header `{name}` is not valid, or its value is not valid"
            ));
        };
        match self {
            PageResult::Error(_) => self,
            PageResult::With(result, mut headers) => {
                headers.append(header, content);
                PageResult::With(result, headers)
            }
            other => {
                let mut headers = HeaderMap::new();
                headers.append(header, content);
                PageResult::With(Box::new(other), headers)
            }
        }
    }

    /// Splits the result into what the page answered and its headers.
    pub(crate) fn into_parts(self) -> (Outcome, HeaderMap) {
        let mut headers = HeaderMap::new();
        let mut result = self;
        loop {
            result = match result {
                PageResult::View(view) => return (Outcome::View(view), headers),
                PageResult::Redirect(location) => return (Outcome::Redirect(location), headers),
                PageResult::NotFound => return (Outcome::NotFound, headers),
                PageResult::Error(error) => return (Outcome::Error(error), headers),
                PageResult::With(inner, more) => {
                    for (name, value) in &more {
                        headers.append(name, value.clone());
                    }
                    *inner
                }
            };
        }
    }
}

/// A page function can return a `Result`: an error becomes [`PageResult::Error`].
impl<T, E> From<Result<T, E>> for PageResult
where
    T: Into<PageResult>,
    E: Display,
{
    fn from(result: Result<T, E>) -> Self {
        match result {
            Ok(page) => page.into(),
            Err(error) => PageResult::Error(error.to_string()),
        }
    }
}

impl From<View> for PageResult {
    fn from(view: View) -> Self {
        PageResult::View(view)
    }
}

impl From<Element> for PageResult {
    fn from(element: Element) -> Self {
        PageResult::View(View::Element(element))
    }
}
