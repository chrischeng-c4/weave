//! The HTML document around a rendered page.

use weave_view::Rendered;

use crate::dev;
use crate::forms;

pub(crate) const NOT_FOUND: &str = "<!DOCTYPE html><html><head><meta charset=\"utf-8\"><title>Not found</title></head><body><h1>404 Not found</h1></body></html>";

pub(crate) const ERROR: &str = "<!DOCTYPE html><html><head><meta charset=\"utf-8\"><title>Error</title></head><body><h1>500 Internal server error</h1></body></html>";

/// The layout of `<weave-island>` when it has no `style` attribute.
const ISLAND_STYLE: &str = "weave-island{display:contents}";

/// A complete HTML document, and what its content security policy needs.
pub(crate) struct Document {
    pub(crate) html: String,
    /// The text of each inline script that the browser runs.
    pub(crate) scripts: Vec<String>,
    /// The text of each `<style>`.
    pub(crate) styles: Vec<String>,
    /// Whether the document loads the browser package, which is WebAssembly.
    pub(crate) wasm: bool,
}

/// Add the loader for the islands in this document. An enhanced form can
/// also bring the first island to a page, so the policy must allow that
/// loader before the form submits. Development mode adds a reload script.
///
/// With `bare_islands` the document was rendered without the `style` attribute
/// of the islands, so it gets the rule for them. The answer to a form does not
/// change the head, so a page that can get an island from one has it at once.
#[allow(clippy::too_many_arguments)]
pub(crate) fn page(
    rendered: Rendered,
    package: Option<&str>,
    folder: &str,
    dev: Option<&str>,
    base_path: &str,
    enhance_forms: bool,
    islands: bool,
    bare_islands: bool,
) -> Document {
    let form = enhance_forms && forms::has_post_form(&rendered.html);
    let wanted = rendered.islands > 0 || (form && islands);
    let loader = package
        .filter(|package| wanted && is_package_name(package))
        .map(|package| {
            format!(
                "import init from \"{base_path}/_weave/{folder}{package}.js\";init({{module_or_path:\"{base_path}/_weave/{folder}{package}_bg.wasm\"}});"
            )
        });
    let wasm = loader.is_some();
    let mut tags: String = loader
        .iter()
        .filter(|_| rendered.islands > 0)
        .map(|code| format!("<script type=\"module\">{code}</script>"))
        .collect();
    let mut scripts = rendered.scripts;
    scripts.extend(loader);
    if form {
        tags.push_str("<script>");
        tags.push_str(forms::SCRIPT);
        tags.push_str("</script>");
        scripts.push(forms::SCRIPT.to_owned());
    }
    if let Some(code) = dev.map(|build| dev::script(build, base_path)) {
        tags.push_str(&format!("<script>{code}</script>"));
        scripts.push(code);
    }
    let mut body = rendered.html;
    let mut styles = rendered.styles;
    if bare_islands && wanted {
        // Without a `<head>`, the parser puts an early `<style>` into it.
        let at = rendered.head_end.unwrap_or(0);
        body.insert_str(at, &format!("<style>{ISLAND_STYLE}</style>"));
        styles.push(ISLAND_STYLE.to_owned());
    }
    let mut html = String::with_capacity(body.len() + tags.len() + 15);
    html.push_str("<!DOCTYPE html>");
    insert(&mut html, &body, &tags);
    Document {
        html,
        scripts,
        styles,
        wasm,
    }
}

/// A built-in page, with the reload script in the development mode.
pub(crate) fn plain(document: &str, dev: Option<&str>, base_path: &str) -> Document {
    let code = dev.map(|build| dev::script(build, base_path));
    let tag = code
        .as_ref()
        .map(|code| format!("<script>{code}</script>"))
        .unwrap_or_default();
    let mut html = String::with_capacity(document.len() + tag.len());
    insert(&mut html, document, &tag);
    Document {
        html,
        scripts: code.into_iter().collect(),
        styles: Vec::new(),
        wasm: false,
    }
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
