//! The server renderer: a view tree to an HTML string.

use crate::escape;
use crate::view::{AttrValue, Element, View};

/// Elements that have no content and no end tag.
const VOID: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source",
    "track", "wbr",
];

/// Elements whose text the browser does not decode, so the renderer must not escape it.
const RAW_TEXT: &[&str] = &["script", "style"];

/// The result of [`render`].
pub struct Rendered {
    /// The HTML.
    pub html: String,
    /// The number of islands in the HTML. The server adds the script only when it is not zero.
    pub islands: usize,
}

/// Renders a view to HTML.
///
/// Each island runs in its own reactive scope, and the scope is disposed when
/// the island is written. The function is synchronous, so a signal never
/// crosses an `.await`.
pub fn render(view: View) -> Rendered {
    let mut rendered = Rendered {
        html: String::new(),
        islands: 0,
    };
    write(view, &mut rendered, false);
    rendered
}

fn write(view: View, out: &mut Rendered, raw: bool) {
    match view {
        View::Empty => {}
        View::Text(text) => write_text(&text, out, raw),
        View::Dynamic(text) => write_text(&text(), out, raw),
        View::Element(element) => write_element(element, out),
        View::Fragment(children) => {
            for child in children {
                write(child, out, raw);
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
            write(body, out, false);
            scope.dispose();
            out.html.push_str("</weave-island>");
        }
    }
}

fn write_text(text: &str, out: &mut Rendered, raw: bool) {
    if raw {
        out.html.push_str(text);
    } else {
        escape::text(text, &mut out.html);
    }
}

fn write_element(element: Element, out: &mut Rendered) {
    let tag = element.tag;
    if !escape::is_name(&tag) {
        return;
    }
    out.html.push('<');
    out.html.push_str(&tag);
    for (name, value) in element.attrs {
        if !escape::is_name(&name) {
            continue;
        }
        let value = match value {
            AttrValue::Flag(false) => continue,
            AttrValue::Flag(true) => None,
            AttrValue::Text(text) => Some(text.into_owned()),
            AttrValue::Dynamic(text) => Some(text()),
        };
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
    let raw = RAW_TEXT.contains(&tag.as_ref());
    for child in element.children {
        write(child, out, raw);
    }
    out.html.push_str("</");
    out.html.push_str(&tag);
    out.html.push('>');
}
