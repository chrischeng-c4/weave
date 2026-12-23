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
