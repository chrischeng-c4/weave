//! What a page function receives and returns.

use std::collections::HashMap;

use axum::http::HeaderMap;
use weave_view::{Element, View};

/// The request that a page function receives.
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
