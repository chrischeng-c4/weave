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
    use serde_json::{Value, json};

    use super::json_of;

    fn number(value: impl Into<Value>) -> Value {
        json!({ "type": "number", "value": value.into() })
    }

    #[test]
    fn a_remote_value_is_the_json_that_chromium_gives() {
        let remote = json!({ "type": "object", "internalId": "1", "value": [
            ["list", { "type": "array", "value": [
                number(1), number(1.5), number("NaN"), number("-0"),
                { "type": "string", "value": "x" },
                { "type": "boolean", "value": false },
                { "type": "null" },
                { "type": "undefined" },
            ] }],
            ["gone", { "type": "undefined" }],
            ["deep", { "type": "object", "value": [["a", { "type": "string", "value": "b" }]] }],
            ["nodes", { "type": "nodelist", "value": [{ "type": "node", "sharedId": "1", "value": {} }] }],
            ["date", { "type": "date", "value": "1970-01-01T00:00:00.000Z" }],
            ["rect", { "type": "object" }],
        ] });
        assert_eq!(
            json_of(&remote),
            Ok(json!({
                "list": [1, 1.5, null, 0, "x", false, null, null],
                "deep": { "a": "b" },
                "nodes": { "0": {} },
                "date": {},
                "rect": {},
            }))
        );
    }

    /// BiDi gives the content of an object only once.
    #[test]
    fn an_object_that_is_there_again_has_its_content_again() {
        let list = json!({ "type": "array", "internalId": "7", "value": [number(1)] });
        let again = json!({ "type": "array", "internalId": "7" });
        let remote = json!({ "type": "object", "value": [
            ["a", list], ["b", again], ["c", { "type": "array", "value": [again] }],
        ] });
        assert_eq!(
            json_of(&remote),
            Ok(json!({ "a": [1], "b": [1], "c": [[1]] }))
        );
    }

    /// It must not become an empty value.
    #[test]
    fn a_value_that_cannot_be_json_is_an_error() {
        let circle = json!({ "type": "object", "internalId": "1", "value": [
            ["self", { "type": "object", "internalId": "1" }],
        ] });
        let part = json!({ "type": "array", "value": [{ "type": "symbol" }] });
        for remote in [
            circle,
            part,
            json!({ "type": "bigint", "value": "10" }),
            json!({ "type": "typedarray" }),
            json!({ "type": "proxy" }),
            json!({ "type": "array" }),
            json!({ "type": "array", "internalId": "unknown" }),
            json!({}),
        ] {
            assert!(json_of(&remote).is_err(), "{remote}");
        }
    }
}
