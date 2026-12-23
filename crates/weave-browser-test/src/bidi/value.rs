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
