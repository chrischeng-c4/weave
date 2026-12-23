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
