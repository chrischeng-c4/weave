//! The text of a URL.

use percent_encoding::{AsciiSet, CONTROLS, utf8_percent_encode};

/// A URL cannot hold these characters as they are. Every byte outside ASCII is
/// encoded too. `%` is not in the set, so an encoded URL does not change.
const UNSAFE: &AsciiSet = &CONTROLS.add(b' ').add(b'"').add(b'<').add(b'>').add(b'`');

pub(crate) fn encode(url: &str) -> String {
    utf8_percent_encode(url, UNSAFE).to_string()
}

/// A browser reads `\` as `/`, and it removes tabs and line breaks from a URL.
/// So a URL with one of them can point somewhere else than it seems to.
fn is_plain(url: &str) -> bool {
    !url.contains(|c: char| c == '\\' || c.is_ascii_control())
}

/// A path on this site: `/` first, and not `//`, which names another host.
pub(crate) fn is_path(url: &str) -> bool {
    url.starts_with('/') && !url.starts_with("//") && is_plain(url)
}

/// A complete `http` or `https` URL with a host.
pub(crate) fn is_web(url: &str) -> bool {
    after_scheme(url).is_some_and(|rest| !rest.is_empty() && !rest.starts_with(['/', '?', '#']))
        && is_plain(url)
}

/// What follows `http://` or `https://`.
pub(crate) fn after_scheme(url: &str) -> Option<&str> {
    ["http://", "https://"].iter().find_map(|scheme| {
        let start = url.get(..scheme.len())?;
        start
            .eq_ignore_ascii_case(scheme)
            .then(|| &url[scheme.len()..])
    })
}
