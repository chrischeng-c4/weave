#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::{Order, body_was_read, event};
    use crate::record::{PostRule, Record};

    const PAGE: &str = "Content-Security-Policy: The page\u{2019}s settings ";

    fn log(level: &str, text: &str) -> Value {
        json!({ "type": "event", "method": "log.entryAdded", "params": {
            "type": "javascript", "level": level, "text": text,
        } })
    }

    fn violation(text: &str) -> Vec<String> {
        let mut record = Record::default();
        assert_eq!(event(&log("error", text), &mut record), None);
        assert_eq!(record.console, [format!("error: {text}")]);
        record.violations
    }

    #[test]
    fn a_violation_has_the_form_of_chromium() {
        for (text, form) in [
            (
                "blocked an inline style (style-src-attr) from being applied because it violates \
                 the following directive: \u{201c}default-src 'none'\u{201d}. Consider using a hash \
                 ('sha256-8f9=', requires 'unsafe-hashes' for style attributes) or a nonce.\n\
                 Source: color:red",
                "style-src-attr blocked inline content",
            ),
            (
                "blocked an inline script (script-src-elem) from being executed because it \
                 violates the following directive: \u{201c}default-src 'none'\u{201d}. Consider \
                 using a hash ('sha256-a4a=') or a nonce.",
                "script-src-elem blocked inline content",
            ),
            (
                "blocked the loading of a resource (img-src) at http://127.0.0.1:1/a.png?b=(c) \
                 because it violates the following directive: \u{201c}default-src 'none'\u{201d}",
                "img-src blocked http://127.0.0.1:1/a.png?b=(c)",
            ),
            (
                "blocked a script (script-src-elem) at http://127.0.0.1:2/x.js from being \
                 executed because it violates the following directive: \u{201c}default-src \
                 'none'\u{201d}",
                "script-src-elem blocked http://127.0.0.1:2/x.js",
            ),
        ] {
            assert_eq!(violation(&format!("{PAGE}{text}")), [form]);
        }
    }

    #[test]
    fn a_policy_entry_that_cannot_be_read_is_there_in_full() {
        let text = "Content-Security-Policy: Something new (Version 2) happened.";
        assert_eq!(violation(text), [text]);
    }

    #[test]
    fn a_console_line_has_the_level_and_the_values() {
        let mut record = Record::default();
        let console = json!({ "type": "event", "method": "log.entryAdded", "params": {
            "type": "console", "level": "warn", "method": "warn", "text": "a 1 Object(1)",
            "args": [
                { "type": "string", "value": "a" },
                { "type": "number", "value": 1 },
                { "type": "boolean", "value": true },
                { "type": "object", "value": [] },
                { "type": "undefined" },
            ],
        } });
        event(&console, &mut record);
        event(&log("error", "Error: thrown"), &mut record);
        event(&log("warn", "This is old."), &mut record);
        assert_eq!(
            record.console,
            [
                "warning: a 1 true Object undefined",
                "exception: Error: thrown",
                "warning: This is old."
            ]
        );
        assert!(record.violations.is_empty());
    }

    fn sent(id: &str, method: &str, path: &str, size: u32, redirects: u32) -> Value {
        json!({ "type": "event", "method": "network.beforeRequestSent", "params": {
            "context": "tab", "isBlocked": true, "redirectCount": redirects,
            "request": {
                "request": id, "method": method, "url": format!("http://a{path}"),
                "destination": "", "initiatorType": "fetch", "bodySize": size,
                "headers": [
                    { "name": "X-Test", "value": { "type": "string", "value": "yes" } },
                    { "name": "X-Raw", "value": { "type": "base64", "value": "6Q==" } },
                ],
            },
        } })
    }

    fn ended(method: &str, id: &str, problem: &str) -> Value {
        json!({ "type": "event", "method": method, "params": {
            "context": "tab", "errorText": problem, "redirectCount": 0,
            "request": { "request": id, "destination": "" }, "response": { "status": 200 },
        } })
    }

    /// The command, for a request without a body.
    fn command(record: &mut Record, method: &str, path: &str) -> Option<(&'static str, Value)> {
        match event(&sent("1", method, path, 0, 0), record)? {
            Order::Send(method, params) => Some((method, params)),
            Order::ReadBody(_) => panic!("there is no body"),
        }
    }

    #[test]
    fn the_rule_says_what_happens_to_a_request() {
        let mut record = Record::default();
        assert_eq!(
            command(&mut record, "POST", "/"),
            Some(("network.continueRequest", json!({ "request": "1" })))
        );
        record.rule = PostRule::Fail;
        assert_eq!(
            command(&mut record, "GET", "/").unwrap().0,
            "network.continueRequest"
        );
        assert_eq!(
            command(&mut record, "POST", "/"),
            Some(("network.failRequest", json!({ "request": "1" })))
        );
        record.paths.insert("/p".to_owned(), PostRule::Hold);
        assert_eq!(command(&mut record, "GET", "/p?q=1"), None);
        assert_eq!(record.held, ["1"]);
        record.paths.insert(
            "/p".to_owned(),
            PostRule::Answer {
                status: 503,
                body: "é".to_owned(),
            },
        );
        let (method, params) = command(&mut record, "GET", "/p").unwrap();
        assert_eq!(method, "network.provideResponse");
        assert_eq!(
            (&params["statusCode"], &params["body"]["value"]),
            (&json!(503), &json!("é"))
        );
        assert_eq!(record.requests.len(), 5);
        assert_eq!(record.requests[0].header("x-test"), Some("yes"));
        assert_eq!(record.requests[0].kind, "Fetch");
    }

    /// Nobody may see the request without its body.
    #[test]
    fn a_request_is_recorded_when_its_body_is_there() {
        let mut record = Record::default();
        let paused = sent("1", "POST", "/", 3, 0);
        let Some(Order::ReadBody(params)) = event(&paused, &mut record) else {
            panic!("the body is read first");
        };
        assert!(record.requests.is_empty());
        for (reply, body) in [
            (
                json!({ "bytes": { "type": "string", "value": "a=1" } }),
                Some("a=1"),
            ),
            (
                json!({ "bytes": { "type": "base64", "value": "w6k=" } }),
                Some("é"),
            ),
            (Value::Null, None),
        ] {
            let order = body_was_read(&params, &reply, &mut record);
            assert!(matches!(
                order,
                Some(Order::Send("network.continueRequest", _))
            ));
            assert_eq!(record.requests.last().unwrap().body.as_deref(), body);
        }
    }

    #[test]
    fn an_end_is_done_failed_or_cancelled() {
        let mut record = Record::default();
        for (id, method, problem) in [
            ("1", "network.responseCompleted", ""),
            ("2", "network.fetchError", "NS_ERROR_ABORT"),
            ("3", "network.fetchError", "NS_BINDING_ABORTED"),
            ("4", "network.responseStarted", ""),
        ] {
            event(&sent(id, "GET", &format!("/{id}"), 0, 0), &mut record);
            event(&ended(method, id, problem), &mut record);
        }
        assert_eq!(
            record.request_lines(),
            [
                "GET http://a/1 (done)",
                "GET http://a/2 (failed)",
                "GET http://a/3 (cancelled)",
                "GET http://a/4 (not finished)",
            ]
        );
        // The hops of a redirect have one id. The first one ended.
        event(&sent("5", "GET", "/old", 0, 0), &mut record);
        event(&ended("network.responseCompleted", "5", ""), &mut record);
        event(&sent("5", "GET", "/new", 0, 1), &mut record);
        assert_eq!(
            record.request_lines()[4..],
            [
                "GET http://a/old (redirected)",
                "GET http://a/new (not finished)"
            ]
        );
    }

    #[test]
    fn only_a_page_that_is_not_a_redirect_gives_the_status() {
        let mut record = Record::default();
        let mut answer = |kind: &str, status: u16| {
            let started = json!({ "type": "event", "method": "network.responseStarted", "params": {
                "context": "tab", "request": { "request": "1", "destination": kind },
                "response": { "status": status },
            } });
            event(&started, &mut record);
            record.document_status
        };
        assert_eq!(answer("document", 404), Some(404));
        assert_eq!(answer("document", 303), Some(404));
        assert_eq!(answer("", 500), Some(404));
        assert_eq!(answer("document", 200), Some(200));
    }

    /// The requests of the browser itself, for example for an update.
    #[test]
    fn a_request_without_a_tab_is_not_one_of_the_page() {
        let mut record = Record::default();
        let mut other = sent("1", "GET", "/", 0, 0);
        other["params"]["context"] = Value::Null;
        other["params"]["isBlocked"] = json!(false);
        assert_eq!(event(&other, &mut record), None);
        assert!(record.requests.is_empty());
    }
}
