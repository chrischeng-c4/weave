//! The values of BiDi. Each one has its type beside it.

use serde_json::{Map, Value, json};

/// The JSON value of a remote value. What JSON does not have, such as `NaN` or
/// `undefined`, is `null`, and an object of the browser is `{}`.
pub(super) fn json_of(remote: &Value) -> Value {
    let value = &remote["value"];
    match remote["type"].as_str().unwrap_or_default() {
        "string" | "boolean" => value.clone(),
        "number" if value == "-0" => json!(0),
        "number" if value.is_number() => value.clone(),
        "number" | "null" | "undefined" => Value::Null,
        "array" => value
            .as_array()
            .into_iter()
            .flatten()
            .map(json_of)
            .collect(),
        "object" => {
            let fields = value.as_array().into_iter().flatten();
            let fields = fields.filter_map(|field| {
                let name = field[0].as_str()?;
                Some((name.to_owned(), json_of(&field[1])))
            });
            Value::Object(fields.collect::<Map<_, _>>())
        }
        _ => json!({}),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::json_of;

    #[test]
    fn a_remote_value_is_the_json_that_chromium_gives() {
        let remote = json!({ "type": "object", "value": [
            ["list", { "type": "array", "value": [
                { "type": "number", "value": 1 },
                { "type": "number", "value": 1.5 },
                { "type": "string", "value": "x" },
                { "type": "boolean", "value": false },
                { "type": "null" },
                { "type": "undefined" },
            ] }],
            ["deep", { "type": "object", "value": [["a", { "type": "string", "value": "b" }]] }],
            ["zero", { "type": "number", "value": "-0" }],
            ["none", { "type": "number", "value": "NaN" }],
            ["node", { "type": "node", "sharedId": "1", "value": { "nodeType": 1 } }],
        ] });
        assert_eq!(
            json_of(&remote),
            json!({
                "list": [1, 1.5, "x", false, null, null],
                "deep": { "a": "b" },
                "zero": 0,
                "none": null,
                "node": {},
            })
        );
    }
}
