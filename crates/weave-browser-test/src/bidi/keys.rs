//! The keys of WebDriver: a character is its own key, and a key without a
//! character has a code of the private use area of Unicode.

const NAMED: [(&str, char); 13] = [
    ("Backspace", '\u{e003}'),
    ("Tab", '\u{e004}'),
    ("Enter", '\u{e006}'),
    ("Escape", '\u{e00c}'),
    ("PageUp", '\u{e00e}'),
    ("PageDown", '\u{e00f}'),
    ("End", '\u{e010}'),
    ("Home", '\u{e011}'),
    ("ArrowLeft", '\u{e012}'),
    ("ArrowUp", '\u{e013}'),
    ("ArrowRight", '\u{e014}'),
    ("ArrowDown", '\u{e015}'),
    ("Space", ' '),
];

/// Whether the character is a key of its own and not a code for another one.
fn is_text(key: char) -> bool {
    !key.is_control() && !('\u{e000}'..='\u{f8ff}').contains(&key)
}

/// The key of a name such as `Enter`, or of one character.
pub(super) fn of_key(key: &str) -> Result<char, String> {
    if let Some((_, code)) = NAMED.iter().find(|(name, _)| *name == key) {
        return Ok(*code);
    }
    let mut chars = key.chars();
    match (chars.next(), chars.next()) {
        (Some(only), None) if is_text(only) => Ok(only),
        _ => Err(format!("the driver of Firefox has no key {key:?}")),
    }
}

/// The keys that type a text. A new line is Enter.
pub(super) fn of_text(text: &str) -> Result<Vec<char>, String> {
    text.chars()
        .map(|key| match key {
            '\n' => of_key("Enter"),
            key if is_text(key) => Ok(key),
            key => Err(format!("the driver of Firefox cannot type {key:?}")),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{of_key, of_text};

    #[test]
    fn a_named_key_has_the_code_of_webdriver() {
        // `\u{e007}` is the Enter of the number block.
        assert_eq!(of_key("Enter"), Ok('\u{e006}'));
        assert_eq!(of_key("ArrowDown"), Ok('\u{e015}'));
        assert_eq!(of_key("Space"), Ok(' '));
        assert_eq!(of_key(" "), Ok(' '));
        assert_eq!(of_key("a"), Ok('a'));
        assert_eq!(of_key("中"), Ok('中'));
    }

    #[test]
    fn an_unknown_key_is_an_error_and_not_a_text() {
        for key in ["F13", "enter", "", "\u{e006}", "\t"] {
            let problem = of_key(key).unwrap_err();
            assert!(problem.contains("no key"), "{problem}");
        }
    }

    #[test]
    fn a_new_line_in_a_text_is_the_enter_key() {
        assert_eq!(of_text("a\n中"), Ok(vec!['a', '\u{e006}', '中']));
    }

    #[test]
    fn a_text_must_not_press_a_key_by_accident() {
        for text in ["a\tb", "a\r\n", "\u{e003}"] {
            assert!(of_text(text).is_err(), "{text:?}");
        }
    }
}
