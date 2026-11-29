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
        && name
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || "-_:.@".contains(character))
}
