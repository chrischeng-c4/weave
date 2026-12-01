//! The HTML document around a rendered page.

use weave_view::Rendered;

pub(crate) const NOT_FOUND: &str = "<!DOCTYPE html><html><head><meta charset=\"utf-8\"><title>Not found</title></head><body><h1>404 Not found</h1></body></html>";

pub(crate) const ERROR: &str = "<!DOCTYPE html><html><head><meta charset=\"utf-8\"><title>Error</title></head><body><h1>500 Internal server error</h1></body></html>";

/// Adds the doctype. Adds the loader script only when the page has an island
/// and the app has a browser package, so a page without an island has no script.
pub(crate) fn page(rendered: Rendered, package: Option<&str>) -> String {
    let mut html = String::with_capacity(rendered.html.len() + 160);
    html.push_str("<!DOCTYPE html>");
    let script = match package {
        Some(package) if rendered.islands > 0 && is_package_name(package) => Some(format!(
            "<script type=\"module\">import init from \"/_weave/{package}.js\";init({{module_or_path:\"/_weave/{package}_bg.wasm\"}});</script>"
        )),
        _ => None,
    };
    match (script, rendered.html.rfind("</body>")) {
        (Some(script), Some(end_of_body)) => {
            html.push_str(&rendered.html[..end_of_body]);
            html.push_str(&script);
            html.push_str(&rendered.html[end_of_body..]);
        }
        (Some(script), None) => {
            html.push_str(&rendered.html);
            html.push_str(&script);
        }
        (None, _) => html.push_str(&rendered.html),
    }
    html
}

/// The name goes into a script, so it must not be able to end the string or the tag.
fn is_package_name(name: &str) -> bool {
    !name.is_empty()
        && name.chars().all(|character| {
            character.is_ascii_alphanumeric() || character == '_' || character == '-'
        })
}
