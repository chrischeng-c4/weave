//! The values of BiDi. Each one has its type beside it.

use serde_json::{Value, json};

/// What an expression gave.
#[derive(Debug, PartialEq)]
pub(super) enum Remote {
    /// A value that JSON has. `undefined` and numbers such as `NaN` are `null`.
    Value(Value),
    /// The handle of an object. The page can give its JSON.
    ///
    /// The answer of BiDi is not enough for it: an object that is there twice
    /// has its content only once.
    Object(String),
}

/// Reads a remote value. A value that JSON does not have is an error, and not
/// an empty value: a test could pass with that without a check.
pub(super) fn read(remote: &Value) -> Result<Remote, String> {
    let value = &remote["value"];
    let kind = remote["type"].as_str().unwrap_or_default();
    Ok(match kind {
        "string" | "boolean" => Remote::Value(value.clone()),
        "number" if value.is_number() => Remote::Value(value.clone()),
        "number" | "null" | "undefined" => Remote::Value(Value::Null),
        "function" => Remote::Value(json!({})),
        "bigint" | "symbol" => return Err(format!("a {kind} has no JSON value")),
        _ => match remote["handle"].as_str() {
            Some(handle) => Remote::Object(handle.to_owned()),
            None => return Err(format!("Firefox gave a value without a handle: {remote}")),
        },
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{Remote, read};

    #[test]
    fn a_simple_value_is_there_at_once() {
        for (remote, value) in [
            (json!({ "type": "string", "value": "x" }), json!("x")),
            (json!({ "type": "boolean", "value": false }), json!(false)),
            (json!({ "type": "number", "value": 1.5 }), json!(1.5)),
            (json!({ "type": "number", "value": "NaN" }), json!(null)),
            (json!({ "type": "null" }), json!(null)),
            (json!({ "type": "undefined" }), json!(null)),
            (json!({ "type": "function", "handle": "1" }), json!({})),
        ] {
            assert_eq!(read(&remote), Ok(Remote::Value(value)), "{remote}");
        }
    }

    #[test]
    fn an_object_is_read_through_its_handle() {
        for kind in ["object", "array", "node", "typedarray"] {
            assert_eq!(
                read(&json!({ "type": kind, "handle": "7", "value": [] })),
                Ok(Remote::Object("7".to_owned()))
            );
        }
    }

    /// It must not become an empty value.
    #[test]
    fn a_value_without_json_and_without_a_handle_is_an_error() {
        for remote in [
            json!({ "type": "bigint", "value": "10", "handle": "1" }),
            json!({ "type": "symbol", "handle": "1" }),
            json!({ "type": "object" }),
            json!({}),
        ] {
            assert!(read(&remote).is_err(), "{remote}");
        }
    }
}
