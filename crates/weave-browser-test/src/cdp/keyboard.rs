//! Key descriptor mapping for trusted CDP `Input.dispatchKeyEvent` calls.

use serde_json::{Value, json};

struct KeySpec {
    code: String,
    vk: u32,
    text: Option<String>,
}

fn key_spec(key: &str) -> KeySpec {
    match key {
        "Escape" => KeySpec {
            code: "Escape".into(),
            vk: 27,
            text: None,
        },
        "Tab" => KeySpec {
            code: "Tab".into(),
            vk: 9,
            text: None,
        },
        "Enter" => KeySpec {
            code: "Enter".into(),
            vk: 13,
            text: Some("\r".into()),
        },
        "Backspace" => KeySpec {
            code: "Backspace".into(),
            vk: 8,
            text: None,
        },
        "ArrowLeft" => KeySpec {
            code: "ArrowLeft".into(),
            vk: 37,
            text: None,
        },
        "ArrowUp" => KeySpec {
            code: "ArrowUp".into(),
            vk: 38,
            text: None,
        },
        "ArrowRight" => KeySpec {
            code: "ArrowRight".into(),
            vk: 39,
            text: None,
        },
        "ArrowDown" => KeySpec {
            code: "ArrowDown".into(),
            vk: 40,
            text: None,
        },
        "Home" => KeySpec {
            code: "Home".into(),
            vk: 36,
            text: None,
        },
        "End" => KeySpec {
            code: "End".into(),
            vk: 35,
            text: None,
        },
        "PageUp" => KeySpec {
            code: "PageUp".into(),
            vk: 33,
            text: None,
        },
        "PageDown" => KeySpec {
            code: "PageDown".into(),
            vk: 34,
            text: None,
        },
        "Insert" => KeySpec {
            code: "Insert".into(),
            vk: 45,
            text: None,
        },
        "Delete" => KeySpec {
            code: "Delete".into(),
            vk: 46,
            text: None,
        },
        "Shift" => KeySpec {
            code: "ShiftLeft".into(),
            vk: 16,
            text: None,
        },
        "Control" => KeySpec {
            code: "ControlLeft".into(),
            vk: 17,
            text: None,
        },
        "Alt" => KeySpec {
            code: "AltLeft".into(),
            vk: 18,
            text: None,
        },
        "Meta" => KeySpec {
            code: "MetaLeft".into(),
            vk: 91,
            text: None,
        },
        " " | "Space" => KeySpec {
            code: "Space".into(),
            vk: 32,
            text: Some(" ".into()),
        },
        other => {
            let mut chars = other.chars();
            match (chars.next(), chars.next()) {
                (Some(ch), None) if ch.is_ascii_alphabetic() => {
                    let upper = ch.to_ascii_uppercase();
                    KeySpec {
                        code: format!("Key{upper}"),
                        vk: upper as u32,
                        text: Some(other.to_owned()),
                    }
                }
                (Some(ch), None) if ch.is_ascii_digit() => KeySpec {
                    code: format!("Digit{ch}"),
                    vk: ch as u32,
                    text: Some(other.to_owned()),
                },
                (Some(ch), None) if !ch.is_control() => KeySpec {
                    code: String::new(),
                    vk: 0,
                    text: Some(other.to_owned()),
                },
                _ => KeySpec {
                    code: other.to_owned(),
                    vk: 0,
                    text: None,
                },
            }
        }
    }
}

/// Returns the `(keyDown|rawKeyDown, keyUp)` CDP `Input.dispatchKeyEvent`
/// parameter payloads for pressing `key`.
pub(crate) fn cdp_key_events(key: &str) -> [Value; 2] {
    let normalized = if key == "Space" { " " } else { key };
    let spec = key_spec(key);
    let down = match spec.text {
        Some(text) => json!({
            "type": "keyDown",
            "key": normalized,
            "code": spec.code,
            "windowsVirtualKeyCode": spec.vk,
            "nativeVirtualKeyCode": spec.vk,
            "text": text,
            "unmodifiedText": text,
        }),
        None => json!({
            "type": "rawKeyDown",
            "key": normalized,
            "code": spec.code,
            "windowsVirtualKeyCode": spec.vk,
            "nativeVirtualKeyCode": spec.vk,
        }),
    };
    let up = json!({
        "type": "keyUp",
        "key": normalized,
        "code": spec.code,
        "windowsVirtualKeyCode": spec.vk,
        "nativeVirtualKeyCode": spec.vk,
    });
    [down, up]
}

#[cfg(test)]
mod tests {
    use super::cdp_key_events;

    #[test]
    fn named_navigation_and_control_keys_emit_raw_keydown_and_keyup() {
        for (key, expected_vk) in [
            ("Escape", 27),
            ("Tab", 9),
            ("Backspace", 8),
            ("ArrowLeft", 37),
            ("ArrowUp", 38),
            ("ArrowRight", 39),
            ("ArrowDown", 40),
            ("Home", 36),
            ("End", 35),
            ("PageUp", 33),
            ("PageDown", 34),
        ] {
            let [down, up] = cdp_key_events(key);
            assert_eq!(down["type"], "rawKeyDown");
            assert_eq!(down["key"], key);
            assert_eq!(down["code"], key);
            assert_eq!(down["windowsVirtualKeyCode"], expected_vk);
            assert!(down.get("text").is_none());
            assert_eq!(up["type"], "keyUp");
            assert_eq!(up["key"], key);
            assert_eq!(up["windowsVirtualKeyCode"], expected_vk);
        }
    }

    #[test]
    fn enter_space_and_character_keys_emit_text_and_fallback_keys() {
        let [enter_down, enter_up] = cdp_key_events("Enter");
        assert_eq!(enter_down["type"], "keyDown");
        assert_eq!(enter_down["text"], "\r");
        assert_eq!(enter_down["windowsVirtualKeyCode"], 13);
        assert_eq!(enter_up["type"], "keyUp");

        for space in [" ", "Space"] {
            let [down, up] = cdp_key_events(space);
            assert_eq!(down["type"], "keyDown");
            assert_eq!(down["key"], " ");
            assert_eq!(down["code"], "Space");
            assert_eq!(down["text"], " ");
            assert_eq!(down["windowsVirtualKeyCode"], 32);
            assert_eq!(up["key"], " ");
        }

        let [alpha_down, _] = cdp_key_events("a");
        assert_eq!(alpha_down["code"], "KeyA");
        assert_eq!(alpha_down["windowsVirtualKeyCode"], 'A' as u32);
        assert_eq!(alpha_down["text"], "a");

        let [digit_down, _] = cdp_key_events("7");
        assert_eq!(digit_down["code"], "Digit7");
        assert_eq!(digit_down["windowsVirtualKeyCode"], '7' as u32);
        assert_eq!(digit_down["text"], "7");

        let [punct_down, _] = cdp_key_events("/");
        assert_eq!(punct_down["code"], "");
        assert_eq!(punct_down["windowsVirtualKeyCode"], 0);
        assert_eq!(punct_down["text"], "/");

        let [fallback_down, _] = cdp_key_events("F1");
        assert_eq!(fallback_down["type"], "rawKeyDown");
        assert_eq!(fallback_down["code"], "F1");
        assert_eq!(fallback_down["windowsVirtualKeyCode"], 0);

        let [control, release] = cdp_key_events("\u{1b}");
        assert_eq!(control["type"], "rawKeyDown");
        assert!(control.get("text").is_none());
        assert_eq!(release["type"], "keyUp");
    }
}
