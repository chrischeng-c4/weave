//! Prefix path normalization and joining for apps served under a subpath.

/// Normalizes a configured base path to either `""` or `"/prefix"` (no trailing slash).
///
/// # Panics
///
/// Panics if `raw` contains characters that cannot safely appear in an HTML
/// attribute, JavaScript string literal, or HTTP `Location` path.
#[must_use]
pub fn normalize_base_path(raw: &str) -> String {
    let trimmed = raw.trim().trim_matches('/');
    if trimmed.is_empty() {
        return String::new();
    }
    assert!(
        !trimmed.contains(|c: char| {
            c.is_ascii_control() || matches!(c, '\\' | '"' | '\'' | '<' | '>' | '?' | '#' | ' ')
        }),
        "weave: invalid base_path {raw:?}"
    );
    let segments: Vec<&str> = trimmed.split('/').filter(|s| !s.is_empty()).collect();
    if segments.is_empty() {
        String::new()
    } else {
        format!("/{}", segments.join("/"))
    }
}

/// Normalizes a configured base path to either `""` or `"/prefix"` (no trailing slash).
#[cfg_attr(not(feature = "ssr"), allow(dead_code))]
pub(crate) fn normalize(raw: &str) -> String {
    normalize_base_path(raw)
}

/// Joins a base path with an app-relative path for links and navigation.
///
/// `base_path` is normalized with [`normalize_base_path`]. A path that starts
/// with a single `/` gets it as a prefix (`"/tw/springs/guanziling"`). The home
/// page keeps its `/`, with or without a query or a fragment: `"/"` gives
/// `"/tw/springs/"`, `"/?tab=1"` gives `"/tw/springs/?tab=1"` and `"/#map"`
/// gives `"/tw/springs/#map"`. These are the addresses that
/// `PageResult::Redirect` and `PageRequest::href` give.
///
/// An empty path gives the base path alone (`"/tw/springs"`). External URLs
/// (`https://...`), protocol-relative URLs (`//host/...`), and a fragment
/// (`#section`) or a query (`?tab=1`) without a path are returned unchanged.
#[must_use]
pub fn join_base_path(base_path: &str, path: &str) -> String {
    let base = normalize_base_path(base_path);
    if path.is_empty() && !base.is_empty() {
        return base;
    }
    join(&base, path)
}

/// Prepends a normalized `base_path` (`""` or `"/prefix"`) to an app-relative path.
///
/// Paths that do not start with a single `/` (such as `https://...`, `//host/...`,
/// `#anchor`, or `?query`) are returned unchanged.
#[cfg_attr(not(feature = "ssr"), allow(dead_code))]
pub(crate) fn join(base_path: &str, path: &str) -> String {
    if base_path.is_empty() || !path.starts_with('/') || path.starts_with("//") {
        return path.to_owned();
    }
    format!("{base_path}{path}")
}

/// `path` of this app as the browser asks for it: with the base path of
/// `<meta name="weave-base-path">`, by the rules of [`join`].
#[cfg(target_arch = "wasm32")]
pub(crate) fn in_browser(path: &str) -> String {
    let base_path = web_sys::window()
        .and_then(|window| window.document())
        .and_then(|document| {
            document
                .query_selector("meta[name=\"weave-base-path\"]")
                .ok()
                .flatten()
        })
        .and_then(|element| element.get_attribute("content"))
        .unwrap_or_default();
    from_meta(&base_path, path)
}

/// `path` with the content of `<meta name="weave-base-path">` before it.
#[cfg(any(test, target_arch = "wasm32"))]
fn from_meta(content: &str, path: &str) -> String {
    join(content.trim().trim_end_matches('/'), path)
}

#[cfg(test)]
mod tests {
    use super::{from_meta, join, normalize};

    #[test]
    fn normalizes_prefixes() {
        assert_eq!(normalize(""), "");
        assert_eq!(normalize("/"), "");
        assert_eq!(normalize("///"), "");
        assert_eq!(normalize("app"), "/app");
        assert_eq!(normalize("/app"), "/app");
        assert_eq!(normalize("/app/"), "/app");
        assert_eq!(normalize("/a/b/"), "/a/b");
        assert_eq!(normalize("  /spec-platform/  "), "/spec-platform");
    }

    #[test]
    fn reads_the_content_of_the_meta_element() {
        assert_eq!(from_meta("/app", "/feed"), "/app/feed");
        assert_eq!(from_meta("  /app  ", "/feed"), "/app/feed");
        assert_eq!(from_meta("/app/", "/feed"), "/app/feed");
        assert_eq!(from_meta(" /app/ ", "/feed"), "/app/feed");
        assert_eq!(from_meta("", "/feed"), "/feed");
        assert_eq!(from_meta("/", "/feed"), "/feed");
        assert_eq!(from_meta("/app", "relative"), "relative");
    }

    #[test]
    fn the_three_joins_give_one_address_for_the_home_page() {
        for path in ["/", "/?x", "/#x"] {
            let address = format!("/app{path}");
            assert_eq!(join("/app", path), address);
            assert_eq!(super::join_base_path("/app", path), address);
            assert_eq!(from_meta("/app", path), address);
            assert_eq!(join("", path), path);
            assert_eq!(super::join_base_path("", path), path);
            assert_eq!(from_meta("", path), path);
        }
    }

    #[test]
    fn joins_paths() {
        assert_eq!(join("", "/"), "/");
        assert_eq!(join("", "/tasks"), "/tasks");
        assert_eq!(join("/app", "/"), "/app/");
        assert_eq!(join("/app", "/tasks"), "/app/tasks");
        assert_eq!(join("/app", "/tasks?a=1#b"), "/app/tasks?a=1#b");
        assert_eq!(join("/app", "https://example.com"), "https://example.com");
        assert_eq!(join("/app", "//other.example/x"), "//other.example/x");
        assert_eq!(join("/app", "#section"), "#section");
    }
}
