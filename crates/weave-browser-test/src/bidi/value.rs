//! The values of BiDi. Each one has its type beside it.

use std::collections::HashMap;

use serde_json::{Map, Value, json};

/// The objects that were read, by their id. `None` is one that is not
/// complete yet.
type Seen = HashMap<String, Option<Value>>;

/// The JSON of a remote value, as Chromium gives it. ADR 0029 has the few values
/// that differ.
///
/// `undefined` and numbers such as `NaN` are `null`, and an object of the
/// browser is `{}`. A value that cannot be JSON is an error and not an empty
/// value: a test could pass with that without a check.
pub(super) fn json_of(remote: &Value) -> Result<Value, String> {
    read(remote, &mut Seen::new())
}

fn read(remote: &Value, seen: &mut Seen) -> Result<Value, String> {
    let kind = remote["type"].as_str().unwrap_or_default();
    let value = &remote["value"];
    Ok(match kind {
        "string" | "boolean" => value.clone(),
        "number" if value == "-0" => json!(0),
        "number" if value.is_number() => value.clone(),
        "number" | "null" | "undefined" => Value::Null,
        "object" | "array" | "nodelist" | "htmlcollection" => return object(kind, remote, seen),
        "date" | "error" | "function" | "map" | "node" | "promise" | "regexp" | "set"
        | "weakmap" | "weakset" => json!({}),
        _ => return Err(format!("a value of the type `{kind}` has no JSON")),
    })
}

fn object(kind: &str, remote: &Value, seen: &mut Seen) -> Result<Value, String> {
    let id = remote["internalId"].as_str();
    let Some(parts) = remote["value"].as_array() else {
        // Only the first one of an object that is there again has the content.
        return match id.map(|id| seen.get(id)) {
            Some(Some(Some(first))) => Ok(first.clone()),
            Some(Some(None)) => Err("an object that has itself in it has no JSON".to_owned()),
            // An object of the browser, for example a `DOMRect`.
            None if kind == "object" => Ok(json!({})),
            _ => Err(format!("Firefox gave no content for a value: {remote}")),
        };
    };
    if let Some(id) = id {
        seen.insert(id.to_owned(), None);
    }
    let value = match kind {
        "array" => {
            let parts = parts.iter().map(|part| read(part, seen));
            Value::Array(parts.collect::<Result<_, _>>()?)
        }
        "object" => {
            let mut fields = Map::new();
            for part in parts.iter().filter(|part| part[1]["type"] != "undefined") {
                let name = part[0].as_str().unwrap_or_default().to_owned();
                fields.insert(name, read(&part[1], seen)?);
            }
            Value::Object(fields)
        }
        // A list of nodes is an object with the numbers as names.
        _ => {
            let nodes = (0..parts.len()).map(|at| (at.to_string(), json!({})));
            Value::Object(nodes.collect())
        }
    };
    if let Some(id) = id {
        seen.insert(id.to_owned(), Some(value.clone()));
    }
    Ok(value)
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
