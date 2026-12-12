//! The server renderer: a view tree to an HTML string.

use std::borrow::Cow;

use crate::escape;
use crate::head;
use crate::view::{AttrValue, Element, View};

/// Elements that have no content and no end tag.
const VOID: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source",
    "track", "wbr",
];

/// The result of [`render`].
#[non_exhaustive]
pub struct Rendered {
    /// The HTML.
    pub html: String,
    /// The number of islands in the HTML. The server adds the script only when it is not zero.
    pub islands: usize,
    /// The text of each `<script>` that the browser runs from the page: no
    /// `src`, and a JavaScript type, `module`, `importmap` or
    /// `speculationrules`. It is the text as it is in [`Rendered::html`]. A
    /// content security policy needs a hash of each one.
    pub scripts: Vec<String>,
    /// The text of each `<style>`, as it is in [`Rendered::html`].
    pub styles: Vec<String>,
}

/// Renders a view to HTML.
///
/// Each island runs in its own reactive scope, and the scope is disposed when
/// the island is written. The function is synchronous, so a signal never
/// crosses an `.await`.
///
/// The children of each [`crate::Head`] go into the `<head>` element, in the
/// order of the document.
pub fn render(mut view: View) -> Rendered {
    let head = head::take_head(&mut view);
    render_with_head(view, head)
}

/// Renders a view to HTML, with `head` as more children of its `<head>`
/// element. A later item of `head` wins over an earlier item of the same kind.
/// A [`crate::Head`] that is still in `view` is not written.
pub fn render_with_head(view: View, head: Vec<View>) -> Rendered {
    let mut items = Vec::new();
    head::flatten(head, &mut items);
    let mut state = State {
        html_attrs: Some(head::html_attrs(&mut items)),
        head: Some(items),
        rendered: Rendered {
            html: String::new(),
            islands: 0,
            scripts: Vec::new(),
            styles: Vec::new(),
        },
    };
    write(view, &mut state, Text::Escaped);
    state.rendered
}

/// What the renderer holds while it writes.
struct State {
    rendered: Rendered,
    /// The attributes for the first `<html>` element. `None` after it.
    html_attrs: Option<Vec<(Cow<'static, str>, AttrValue)>>,
    /// The items for the first `<head>` element. `None` after it.
    head: Option<Vec<View>>,
}

/// How the renderer writes the text of an element.
#[derive(Clone, Copy)]
enum Text {
    Escaped,
    /// `<style>`: as it is.
    Raw,
    /// `<script>`: as it is, but the text cannot close the element.
    Script,
}

fn write(view: View, state: &mut State, text: Text) {
    let out = &mut state.rendered;
    match view {
        View::Empty | View::Head(_) => {}
        View::Text(content) => write_text(&content, out, text),
        View::Dynamic(content) => write_text(&content(), out, text),
        View::Element(element) => write_element(element, state),
        View::Fragment(children) => {
            for child in children {
                write(child, state, text);
            }
        }
        View::Island(island) => {
            out.islands += 1;
            out.html
                .push_str("<weave-island style=\"display:contents\" data-name=\"");
            escape::attr(island.name, &mut out.html);
            out.html.push_str("\" data-props=\"");
            escape::attr(&island.props, &mut out.html);
            out.html.push_str("\">");
            let (body, scope) = weave_reactive::scope(island.body);
            write(body, state, Text::Escaped);
            scope.dispose();
            state.rendered.html.push_str("</weave-island>");
        }
    }
}

/// Whether a content security policy checks a `<script>` of this `type`.
/// A data block, for example `application/ld+json`, does not run.
fn is_script_type(kind: &str) -> bool {
    let kind = kind.trim_ascii().to_ascii_lowercase();
    matches!(
        kind.as_str(),
        "" | "module"
            | "importmap"
            | "speculationrules"
            | "text/javascript"
            | "application/javascript"
            | "application/ecmascript"
            | "application/x-javascript"
            | "application/x-ecmascript"
            | "text/ecmascript"
            | "text/jscript"
            | "text/livescript"
            | "text/x-javascript"
            | "text/x-ecmascript"
    )
}

fn write_text(content: &str, out: &mut Rendered, text: Text) {
    match text {
        Text::Escaped => escape::text(content, &mut out.html),
        Text::Raw => out.html.push_str(content),
        // The browser ends a script at `</script`, also inside a string. `<\/`
        // is the same text for JavaScript and for JSON, and it does not end
        // the element. So data in `<script type="application/ld+json">`
        // cannot add markup to the page.
        Text::Script => out.html.push_str(&content.replace("</", "<\\/")),
    }
}

fn write_element(mut element: Element, state: &mut State) {
    if !escape::is_name(&element.tag) {
        return;
    }
    if element.tag == "html"
        && let Some(attrs) = state.html_attrs.take()
    {
        head::set_attrs(&mut element, attrs);
    }
    if element.tag == "head"
        && let Some(more) = state.head.take()
    {
        let mut items = Vec::new();
        head::flatten(std::mem::take(&mut element.children), &mut items);
        items.extend(more);
        element.children = head::unique(items);
    }
    let out = &mut state.rendered;
    let tag = element.tag;
    out.html.push('<');
    out.html.push_str(&tag);
    // For `<script>`: whether the browser takes its code from the page.
    let mut external = false;
    let mut runs = true;
    for (name, value) in element.attrs {
        if !escape::is_name(&name) {
            continue;
        }
        let value = match value {
            AttrValue::Flag(false) => continue,
            AttrValue::Flag(true) => None,
            AttrValue::Text(text) => Some(text.into_owned()),
            AttrValue::Dynamic(text) => Some(text()),
            AttrValue::DynamicFlag(flag) => {
                if !flag() {
                    continue;
                }
                None
            }
        };
        if name.eq_ignore_ascii_case("src") {
            external = true;
        }
        if name.eq_ignore_ascii_case("type") {
            runs = value.as_deref().is_none_or(is_script_type);
        }
        out.html.push(' ');
        out.html.push_str(&name);
        if let Some(value) = value {
            out.html.push_str("=\"");
            escape::attr(&value, &mut out.html);
            out.html.push('"');
        }
    }
    out.html.push('>');
    if VOID.contains(&tag.as_ref()) {
        return;
    }
    let text = match tag.as_ref() {
        "script" => Text::Script,
        "style" => Text::Raw,
        _ => Text::Escaped,
    };
    let start = state.rendered.html.len();
    for child in element.children {
        write(child, state, text);
    }
    let out = &mut state.rendered;
    // The parser turns CRLF and CR into LF, then drops one LF right after
    // these start tags. So a text that starts with a line break of any kind
    // needs another LF. The extra LF goes before a CR or CRLF too.
    if ["textarea", "pre", "listing"]
        .iter()
        .any(|name| tag.eq_ignore_ascii_case(name))
        && out.html[start..].starts_with(['\n', '\r'])
    {
        out.html.insert(start, '\n');
    }
    let content = &out.html[start..];
    if !content.is_empty() {
        match text {
            Text::Script if runs && !external => out.scripts.push(content.to_owned()),
            Text::Raw => out.styles.push(content.to_owned()),
            _ => {}
        }
    }
    state.rendered.html.push_str("</");
    state.rendered.html.push_str(&tag);
    state.rendered.html.push('>');
}
