//! What a page function receives and returns.

use std::collections::HashMap;
use std::fmt::Display;

use std::sync::Arc;

use axum::http::header::CACHE_CONTROL;
use axum::http::{Extensions, HeaderMap, HeaderName, HeaderValue, StatusCode};
use weave_view::{Element, View};

use crate::asset_url;
use crate::base_path;
use crate::cookie::{self, Cookie};
use crate::metadata::Metadata;
use crate::redirect::Kind;
use crate::session::{SessionError, Sessions};
use serde::Serialize;
use serde::de::DeserializeOwned;

const X_ROBOTS_TAG: HeaderName = HeaderName::from_static("x-robots-tag");

/// The request that a page function receives.
#[derive(Clone)]
pub struct PageRequest {
    pub(crate) path: String,
    pub(crate) base_path: String,
    pub(crate) params: HashMap<String, String>,
    pub(crate) query: HashMap<String, String>,
    pub(crate) headers: HeaderMap,
    pub(crate) state: Arc<Extensions>,
    pub(crate) extensions: Arc<Extensions>,
    pub(crate) form: Arc<Form>,
    pub(crate) sessions: Option<Sessions>,
    pub(crate) assets: asset_url::Scope,
}

/// What a form post holds. A request shares it, so a clone copies nothing.
#[derive(Default)]
pub(crate) struct Form {
    pub(crate) fields: Vec<(String, String)>,
    pub(crate) files: Vec<(String, UploadedFile)>,
}

/// A file of a `multipart/form-data` post: see [`PageRequest::file`].
///
/// # Nothing here is checked
///
/// The name and the type are what the client sent. **Do not use the name as a
/// path**: it can hold `/`, `\`, `..`, a TAB (the only ASCII control character
/// that gets through) and characters of Unicode such as direction marks.
/// Escape it before you write it to a log. The type can be any text: check the
/// bytes.
///
/// A browser writes `"`, a carriage return and a line feed in a name as `%22`,
/// `%0D` and `%0A`. Weave does not decode them.
#[derive(Clone)]
pub struct UploadedFile {
    pub(crate) file_name: String,
    pub(crate) content_type: Option<String>,
    pub(crate) bytes: axum::body::Bytes,
}

impl UploadedFile {
    /// The name that the client sent, unchanged. It is not safe as a path.
    pub fn file_name(&self) -> &str {
        &self.file_name
    }

    /// The `content-type` that the client sent for the file, if it sent one
    /// that is visible ASCII. It does not show what the bytes are.
    pub fn content_type(&self) -> Option<&str> {
        self.content_type.as_deref()
    }

    /// The content of the file.
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
}

/// The size, not the content.
impl std::fmt::Debug for UploadedFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UploadedFile")
            .field("file_name", &self.file_name)
            .field("content_type", &self.content_type)
            .field("len", &self.bytes.len())
            .finish()
    }
}

impl PageRequest {
    /// The path of the URL, for example `/blog/first`.
    pub fn path(&self) -> &str {
        &self.path
    }

    /// The configured external base path prefix, either `""` or `"/prefix"`
    /// without a trailing slash.
    pub fn base_path(&self) -> &str {
        &self.base_path
    }

    /// Prefixes an app-relative path (starting with `/`) with [`PageRequest::base_path`].
    ///
    /// External URLs (such as `https://...`), protocol-relative URLs (`//...`),
    /// and relative fragments (`#...`) are returned unchanged.
    ///
    /// Note that [`PageResult::Redirect`] prepends the base path automatically;
    /// use `href` for HTML links, assets, and `<form action=...>`.
    pub fn href(&self, path: &str) -> String {
        base_path::join(&self.base_path, path)
    }

    /// The URL of the file `path` of `public/` with a hash of its content, as
    /// text, for example for the prop of an island or for JSON. In a view,
    /// write `href=asset("/style.css")`: see [`crate::asset`].
    ///
    /// The base path is added. A `?` or `#` stays at the end. It gives the
    /// plain name with [`crate::App::dev`] and for a file that does not exist.
    /// Another URL, such as `https://…`, does not change.
    pub fn asset(&self, path: &str) -> String {
        self.assets.url(path)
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

    /// The value of a field of the form that the browser posted to the
    /// `action` function. If the name occurs more than once, this is the
    /// first value; [`PageRequest::form_all`] gives all of them. A page
    /// function for a GET request has no form fields.
    pub fn form(&self, name: &str) -> Option<&str> {
        self.form
            .fields
            .iter()
            .find(|(field, _)| field == name)
            .map(|(_, value)| value.as_str())
    }

    /// All values of a field of the form, in the order of the body. A group
    /// of check boxes with one name has more than one value.
    pub fn form_all(&self, name: &str) -> Vec<&str> {
        self.form
            .fields
            .iter()
            .filter(|(field, _)| field == name)
            .map(|(_, value)| value.as_str())
            .collect()
    }

    /// The file that the browser posted to the `action` function in the field
    /// `name` of a `multipart/form-data` form. If the field has more than one
    /// file, this is the first one; [`PageRequest::files`] gives all of them.
    /// A file input that the user left empty gives no file.
    ///
    /// The name of the file comes from the client: see [`UploadedFile`].
    pub fn file(&self, name: &str) -> Option<&UploadedFile> {
        self.form
            .files
            .iter()
            .find(|(field, _)| field == name)
            .map(|(_, file)| file)
    }

    /// All files of a field, in the order of the body, for example of an input
    /// with `multiple`.
    pub fn files(&self, name: &str) -> Vec<&UploadedFile> {
        self.form
            .files
            .iter()
            .filter(|(field, _)| field == name)
            .map(|(_, file)| file)
            .collect()
    }

    /// The value of a cookie of the request, decoded from `%XX`. If the request
    /// has the name more than once, this is the first value. Write a cookie
    /// with [`PageResult::cookie`].
    pub fn cookie(&self, name: &str) -> Option<String> {
        cookie::read(&self.headers, name)
    }

    /// The session of the request: see [`Sessions::read`]. `None` without
    /// [`crate::App::sessions`].
    pub fn session<T: DeserializeOwned>(&self) -> Option<T> {
        self.sessions.as_ref()?.read(&self.headers)
    }

    /// The cookie that starts a session: see [`Sessions::start`]. Send it with
    /// [`PageResult::cookie`], after you checked who the user is. A server
    /// function cannot send a cookie, so use an action.
    ///
    /// # Errors
    ///
    /// See [`SessionError`].
    pub fn start_session<T: Serialize>(&self, value: &T) -> Result<Cookie, SessionError> {
        self.configured()?.start(value)
    }

    /// The cookie that ends the session: see [`Sessions::end`]. Without
    /// [`crate::App::sessions`], it removes `__Host-session`, and the server
    /// says so on the standard error stream.
    pub fn end_session(&self) -> Cookie {
        match &self.sessions {
            Some(sessions) => sessions.end(),
            None => {
                eprintln!("weave: {}: {}", self.path, SessionError::NotConfigured);
                Cookie::remove("__Host-session")
            }
        }
    }

    /// Signs the value of a cookie: see [`Sessions::sign`].
    ///
    /// # Errors
    ///
    /// See [`SessionError`].
    pub fn sign(&self, cookie: Cookie) -> Result<Cookie, SessionError> {
        self.configured()?.sign(cookie)
    }

    /// The value of a signed cookie of the request: see
    /// [`Sessions::signed_cookie`]. `None` without [`crate::App::sessions`].
    pub fn signed_cookie(&self, name: &str) -> Option<String> {
        self.sessions.as_ref()?.signed_cookie(&self.headers, name)
    }

    fn configured(&self) -> Result<&Sessions, SessionError> {
        self.sessions.as_ref().ok_or(SessionError::NotConfigured)
    }

    /// The value that [`crate::App::state`] stored for the type `T`.
    ///
    /// The 404 page and the error page can read it too. For a shared value
    /// that changes, store a type with its own lock, for example
    /// `Arc<Mutex<Vec<String>>>`.
    pub fn state<T: Send + Sync + 'static>(&self) -> Option<&T> {
        self.state.get::<T>()
    }

    /// The value of the type `T` that a middleware of [`crate::App::middleware`]
    /// put into the extensions of the request.
    pub fn extension<T: Send + Sync + 'static>(&self) -> Option<&T> {
        self.extensions.get::<T>()
    }
}

/// What a page function returns.
#[non_exhaustive]
pub enum PageResult {
    /// Render this view inside the layout. The status is 200.
    View(View),
    /// Send the browser to another page of this site. The status is 303.
    ///
    /// The value is a path: it starts with `/` and not with `//`, and it has
    /// no `\` and no control character. Another value makes the page an error.
    /// For another site, use [`PageResult::ExternalRedirect`].
    Redirect(String),
    /// Send the browser to another site. The status is 303. The value is a
    /// complete `http` or `https` URL. Do not build it from text of the
    /// request without a check of the host.
    ExternalRedirect(String),
    /// Send the browser to another site with status 302, and no cache keeps
    /// the redirect. The response has `cache-control: no-store` and
    /// `x-robots-tag: noindex, nofollow`. The value is checked like
    /// [`PageResult::ExternalRedirect`]: a complete `http` or `https` URL.
    /// [`PageResult::tracking_redirect`] makes it.
    TrackingRedirect(String),
    /// The page does not exist. The status is 404.
    NotFound,
    /// The page failed. The status is 500. The server writes the message to
    /// the standard error stream and does not send it to the browser.
    Error(String),
    /// A result with response headers. [`PageResult::header`] makes it.
    With(Box<PageResult>, HeaderMap),
    /// A permanent redirect. [`PageResult::permanent`] makes it.
    Permanent(Box<PageResult>),
    /// A result with page metadata. [`PageResult::meta`] makes it.
    Meta(Box<PageResult>, Box<Metadata>),
    /// A view with another status. [`PageResult::status`] makes it.
    Status(Box<PageResult>, StatusCode),
}

/// A [`PageResult`] without its headers.
pub(crate) enum Outcome {
    /// The view and its status. `None` is 200.
    View(View, Option<StatusCode>),
    Redirect {
        target: String,
        external: bool,
        kind: Kind,
    },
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

    /// Gives a view another status than 200, for example 422 for a form that
    /// has errors: the page of the action shows the form again with the
    /// messages. It applies to a view of a page or of an action, not to a
    /// redirect, the 404 page or the error page.
    ///
    /// The status is a success status except 204 and 205, or an error status
    /// of 400 or more. A redirect uses [`PageResult::Redirect`]. A status
    /// that does not fit makes the result an error.
    #[must_use]
    pub fn status(self, code: u16) -> Self {
        match StatusCode::from_u16(code) {
            Ok(status)
                if (status.is_success() && !matches!(code, 204 | 205))
                    || status.is_client_error()
                    || status.is_server_error() =>
            {
                PageResult::Status(Box::new(self), status)
            }
            _ => PageResult::Error(format!("the status {code} cannot be used for a page")),
        }
    }

    /// Adds a cookie to the response: see [`Cookie`]. Call it again for another
    /// cookie. The rules of [`PageResult::header`] apply. A cookie that is not
    /// valid makes the result an error.
    #[must_use]
    pub fn cookie(self, cookie: Cookie) -> Self {
        match cookie.header() {
            Ok(value) => self.header("set-cookie", &value),
            Err(error) => PageResult::Error(error),
        }
    }

    /// Makes a redirect permanent: the status is 308, not 303. A search engine
    /// then keeps the new URL, and a browser can remember the redirect. It
    /// does nothing for a result that is not a redirect, and for
    /// [`PageResult::tracking_redirect`], which stays 302.
    #[must_use]
    pub fn permanent(self) -> Self {
        PageResult::Permanent(Box::new(self))
    }

    /// A redirect to another site for a link that counts its clicks: status
    /// 302, `cache-control: no-store` and `x-robots-tag: noindex, nofollow`.
    /// Browsers and search engines do not keep it.
    ///
    /// The value must be a complete `http` or `https` URL without a control
    /// character or a `\`. Another value makes the page an error, and the
    /// response has no `location` header. The helper does not check the host,
    /// or whether the site may send the reader there. Use it for a fixed link:
    /// do not pass text of the request.
    #[must_use]
    pub fn tracking_redirect(url: impl Into<String>) -> Self {
        PageResult::TrackingRedirect(url.into())
    }

    /// Adds `x-robots-tag: noindex, nofollow` to the response. It is the
    /// header form of [`Metadata::noindex`]: it works for a result that is not
    /// HTML, and for a page without metadata.
    #[must_use]
    pub fn noindex(self) -> Self {
        self.header("x-robots-tag", "noindex, nofollow")
    }

    /// Adds the metadata of the page: see [`Metadata`]. It applies to a view,
    /// also of the 404 page and the error page. A second call replaces the
    /// first one.
    #[must_use]
    pub fn meta(self, metadata: Metadata) -> Self {
        PageResult::Meta(Box::new(self), Box::new(metadata))
    }

    /// Splits the result into what the page answered, its headers and its
    /// metadata.
    pub(crate) fn into_parts(self) -> (Outcome, HeaderMap, Option<Box<Metadata>>) {
        let mut headers = HeaderMap::new();
        let mut meta = None;
        let mut result = self;
        let mut permanent = false;
        let mut status = None;
        // `permanent` can be set by a wrapper after the redirect is seen, so
        // the kind is read when the redirect is returned.
        let redirect = |target, external, permanent: bool| Outcome::Redirect {
            target,
            external,
            kind: if permanent {
                Kind::Permanent
            } else {
                Kind::See
            },
        };
        loop {
            result = match result {
                PageResult::View(view) => return (Outcome::View(view, status), headers, meta),
                PageResult::Redirect(target) => {
                    return (redirect(target, false, permanent), headers, meta);
                }
                PageResult::ExternalRedirect(target) => {
                    return (redirect(target, true, permanent), headers, meta);
                }
                PageResult::TrackingRedirect(target) => {
                    // These replace a header of an outer result with the same name.
                    headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
                    headers.insert(X_ROBOTS_TAG, HeaderValue::from_static("noindex, nofollow"));
                    return (
                        Outcome::Redirect {
                            target,
                            external: true,
                            kind: Kind::Found,
                        },
                        headers,
                        meta,
                    );
                }
                // The outer one is the later call.
                PageResult::Meta(inner, metadata) => {
                    meta.get_or_insert(metadata);
                    *inner
                }
                // The outer one is the later call.
                PageResult::Status(inner, code) => {
                    status.get_or_insert(code);
                    *inner
                }
                PageResult::Permanent(inner) => {
                    permanent = true;
                    *inner
                }
                PageResult::NotFound => return (Outcome::NotFound, headers, meta),
                PageResult::Error(error) => return (Outcome::Error(error), headers, meta),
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
