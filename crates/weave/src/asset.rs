//! [`asset`]: a file of `public/` as an attribute value (ADR 0022).

use weave_view::{AttrValue, IntoAttr};

/// A file of `public/` for an attribute of `view!`: see [`asset`].
pub struct Asset(String);

/// The URL of the file `path` of `public/` with a hash of its content, for an
/// attribute: `href=asset("/style.css")` gives `/style.<hash>.css`, which a
/// browser can keep for a year. The base path of the app is added.
///
/// The server finds the URL while it writes the HTML. In an island, on the
/// server and in the browser, and with `App::dev`, it is the plain name, and so
/// is a file that does not exist. A path that does not start with one `/`, such
/// as `https://…`, does not change. For the URL as text, for example for the
/// prop of an island, call `PageRequest::asset`. See ADR 0022.
pub fn asset(path: impl Into<String>) -> Asset {
    Asset(path.into())
}

impl IntoAttr for Asset {
    fn into_attr(self) -> AttrValue {
        AttrValue::Dynamic(Box::new(move || url(&self.0)))
    }
}

#[cfg(target_arch = "wasm32")]
fn url(path: &str) -> String {
    crate::base_path::in_browser(path)
}

#[cfg(all(not(target_arch = "wasm32"), feature = "ssr"))]
fn url(path: &str) -> String {
    crate::asset_url::in_render(path)
}

#[cfg(all(not(target_arch = "wasm32"), not(feature = "ssr")))]
fn url(path: &str) -> String {
    path.to_owned()
}
