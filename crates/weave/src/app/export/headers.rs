//! The headers that a file can keep, as elements of its `<head>`.

use std::ops::Range;

/// The directives that a browser ignores in a `<meta>` element.
const HEADER_ONLY: [&str; 3] = ["frame-ancestors", "report-uri", "sandbox"];

/// The words before a `:` in `x-robots-tag` that are not the name of a crawler.
const RULES: [&str; 4] = [
    "max-image-preview",
    "max-snippet",
    "max-video-preview",
    "unavailable_after",
];

/// The policy of a header as the policy of a `<meta>` element.
pub(super) fn policy(header: &str) -> Option<String> {
    let kept: Vec<&str> = header
        .split(';')
        .map(str::trim)
        .filter(|directive| {
            directive
                .split_ascii_whitespace()
                .next()
                .is_some_and(|name| !HEADER_ONLY.contains(&name.to_ascii_lowercase().as_str()))
        })
        .collect();
    (!kept.is_empty()).then(|| kept.join("; "))
}

/// The `name` and `content` of the `<meta>` element of one `x-robots-tag`.
pub(super) fn robots(header: &str) -> (String, String) {
    if let Some((agent, rules)) = header.split_once(':') {
        let agent = agent.trim();
        let is_name = !agent.is_empty()
            && agent
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
            && !RULES.contains(&agent.to_ascii_lowercase().as_str());
        if is_name {
            return (agent.to_owned(), rules.trim().to_owned());
        }
    }
    ("robots".to_owned(), header.to_owned())
}

fn attribute(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// Where the tag that starts at `start` ends, after its `>`. A `>` in quotes
/// does not end it.
fn tag_end(html: &str, start: usize) -> usize {
    let mut quote = None;
    for (at, byte) in html.bytes().enumerate().skip(start) {
        match (quote, byte) {
            (None, b'"' | b'\'') => quote = Some(byte),
            (None, b'>') => return at + 1,
            (Some(open), byte) if byte == open => quote = None,
            _ => {}
        }
    }
    html.len()
}

/// Whether the text at `at` is the tag `name`, for example `head` or `/head`.
fn is_tag(html: &str, at: usize, name: &str) -> bool {
    let rest = &html.as_bytes()[at..];
    rest.len() > name.len() + 1
        && rest[0] == b'<'
        && rest[1..=name.len()].eq_ignore_ascii_case(name.as_bytes())
        && matches!(
            rest[name.len() + 1],
            b' ' | b'>' | b'/' | b'\n' | b'\t' | b'\r'
        )
}

/// Whether a tag declares the charset: the attribute `charset`, or the header
/// `content-type`.
fn has_charset(tag: &str) -> bool {
    if tag
        .to_ascii_lowercase()
        .contains(" http-equiv=\"content-type\"")
    {
        return true;
    }
    let mut quote = None;
    tag.char_indices().any(|(at, character)| {
        match (quote, character) {
            (None, '"' | '\'') => quote = Some(character),
            (Some(open), character) if character == open => quote = None,
            (None, ' ') => {
                return tag[at + 1..]
                    .get(..8)
                    .is_some_and(|name| name.eq_ignore_ascii_case("charset="));
            }
            _ => {}
        }
        false
    })
}

/// The `<meta charset>` element of the head, which starts at `from`.
fn charset(html: &str, from: usize) -> Option<Range<usize>> {
    let mut at = from;
    while let Some(found) = html[at..].find('<') {
        let start = at + found;
        if is_tag(html, start, "/head") || is_tag(html, start, "body") {
            return None;
        }
        if html[start..].starts_with("<!--") {
            at = start + html[start..].find("-->")? + 3;
            continue;
        }
        let end = tag_end(html, start);
        if is_tag(html, start, "meta") && has_charset(&html[start..end]) {
            return Some(start..end);
        }
        at = end;
        // The text of these elements is not markup.
        for name in ["script", "style", "title", "textarea"] {
            if is_tag(html, start, name) {
                let close = format!("</{name}");
                at += html[end..].find(&close)?;
            }
        }
    }
    None
}

/// Puts the elements at the start of the head, before each script and style.
/// The charset is the first one, so it stays in the first 1024 bytes. A
/// document that declares none gets `<meta charset="utf-8">`: the server says
/// it in a header.
pub(super) fn write(mut html: String, policies: &[String], robots: &[(String, String)]) -> String {
    let mut at = 0;
    for name in ["!doctype", "html", "head"] {
        if is_tag(&html, at, name) {
            at = tag_end(&html, at);
        }
    }
    let mut elements = match charset(&html, at) {
        Some(range) => {
            let declared = html[range.clone()].to_owned();
            html.replace_range(range, "");
            declared
        }
        None => "<meta charset=\"utf-8\">".to_owned(),
    };
    for policy in policies {
        elements.push_str(&format!(
            "<meta http-equiv=\"content-security-policy\" content=\"{}\">",
            attribute(policy)
        ));
    }
    for (name, content) in robots {
        elements.push_str(&format!(
            "<meta name=\"{}\" content=\"{}\">",
            attribute(name),
            attribute(content)
        ));
    }
    html.insert_str(at, &elements);
    html
}
