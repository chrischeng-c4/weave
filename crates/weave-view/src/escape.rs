//! HTML escaping.

/// Appends `text` as the content of an element.
pub(crate) fn text(text: &str, out: &mut String) {
    for character in text.chars() {
        match character {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            other => out.push(other),
        }
    }
}

/// Appends `value` as the content of a double-quoted attribute.
pub(crate) fn attr(value: &str, out: &mut String) {
    for character in value.chars() {
        match character {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            other => out.push(other),
        }
    }
}

/// True when `name` is safe to write as a tag or attribute name.
///
/// Names come from the `view!` macro, so they are fixed at compile time in
/// normal use. The check stops a name built at run time from breaking out of the tag.
pub(crate) fn is_name(name: &str) -> bool {
    !name.is_empty()
        && name.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b':' | b'.' | b'@')
        })
}

/// Appends `key` escaped so it cannot close or corrupt an HTML comment marker.
///
/// Encodes `%`, `-`, `<` and `>`, which is injective so distinct keys always
/// produce distinct comment markers.
pub(crate) fn comment_key(key: &str, out: &mut String) {
    for character in key.chars() {
        match character {
            '%' => out.push_str("%25"),
            '-' => out.push_str("%2D"),
            '<' => out.push_str("%3C"),
            '>' => out.push_str("%3E"),
            other => out.push(other),
        }
    }
}

/// Returns `key` escaped for an HTML comment marker.
#[cfg(target_arch = "wasm32")]
pub(crate) fn escape_comment_key(key: &str) -> String {
    let mut out = String::with_capacity(key.len());
    comment_key(key, &mut out);
    out
}
