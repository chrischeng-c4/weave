//! The HTML document around a rendered page.

use weave_view::Rendered;

use crate::dev;

pub(crate) const NOT_FOUND: &str = "<!DOCTYPE html><html><head><meta charset=\"utf-8\"><title>Not found</title></head><body><h1>404 Not found</h1></body></html>";

pub(crate) const ERROR: &str = "<!DOCTYPE html><html><head><meta charset=\"utf-8\"><title>Error</title></head><body><h1>500 Internal server error</h1></body></html>";

/// Adds the doctype. Adds the loader script only when the page has an island
/// and the app has a browser package, so a page without an island has no
/// script. In the development mode, every page also gets the reload script.
pub(crate) fn page(rendered: Rendered, package: Option<&str>, dev: Option<&str>) -> String {
    let loader = match package {
        Some(package) if rendered.islands > 0 && is_package_name(package) => Some(format!(
            "<script type=\"module\">import init from \"/_weave/{package}.js\";init({{module_or_path:\"/_weave/{package}_bg.wasm\"}});</script>"
        )),
        _ => None,
    };
    let scripts: String = loader.into_iter().chain(dev.map(dev::script)).collect();
    let mut html = String::with_capacity(rendered.html.len() + scripts.len() + 15);
    html.push_str("<!DOCTYPE html>");
    insert(&mut html, &rendered.html, &scripts);
    html
}

/// A built-in page, with the reload script in the development mode.
pub(crate) fn plain(document: &str, dev: Option<&str>) -> String {
    let scripts = dev.map(dev::script).unwrap_or_default();
    let mut html = String::with_capacity(document.len() + scripts.len());
    insert(&mut html, document, &scripts);
    html
}

/// Writes `document` with `scripts` at the end of its body.
fn insert(html: &mut String, document: &str, scripts: &str) {
    match document.rfind("</body>") {
        Some(end_of_body) if !scripts.is_empty() => {
            html.push_str(&document[..end_of_body]);
            html.push_str(scripts);
            html.push_str(&document[end_of_body..]);
        }
        _ => {
            html.push_str(document);
            html.push_str(scripts);
        }
    }
}

/// The name goes into a script, so it must not be able to end the string or the tag.
fn is_package_name(name: &str) -> bool {
    !name.is_empty()
        && name.chars().all(|character| {
            character.is_ascii_alphanumeric() || character == '_' || character == '-'
        })
}
