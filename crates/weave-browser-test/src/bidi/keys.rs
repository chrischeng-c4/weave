//! The keys of WebDriver: a character is its own key, and a key without a
//! character has a code of the private use area of Unicode.

const NAMED: [(&str, char); 31] = [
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
    ("Insert", '\u{e016}'),
    ("Delete", '\u{e017}'),
    ("Shift", '\u{e008}'),
    ("Control", '\u{e009}'),
    ("Alt", '\u{e00a}'),
    ("Meta", '\u{e03d}'),
    ("F1", '\u{e031}'),
    ("F2", '\u{e032}'),
    ("F3", '\u{e033}'),
    ("F4", '\u{e034}'),
    ("F5", '\u{e035}'),
    ("F6", '\u{e036}'),
    ("F7", '\u{e037}'),
    ("F8", '\u{e038}'),
    ("F9", '\u{e039}'),
    ("F10", '\u{e03a}'),
    ("F11", '\u{e03b}'),
    ("F12", '\u{e03c}'),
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

#[cfg(test)]
mod tests {
    use super::of_key;

    #[test]
    fn a_named_key_has_the_code_of_webdriver() {
        // `\u{e007}` is the Enter of the number block.
        assert_eq!(of_key("Enter"), Ok('\u{e006}'));
        assert_eq!(of_key("ArrowDown"), Ok('\u{e015}'));
        assert_eq!(of_key("Delete"), Ok('\u{e017}'));
        assert_eq!(of_key("F1"), Ok('\u{e031}'));
        assert_eq!(of_key("F12"), Ok('\u{e03c}'));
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
}
