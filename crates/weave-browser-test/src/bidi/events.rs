//! The events of BiDi: what they add to the record, and what a paused request
//! needs.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};

use crate::record::{End, PostRule, Record, Request};

/// What an event needs next.
#[derive(Debug, PartialEq)]
pub(super) enum Order {
    /// A command. Nobody waits for its answer.
    Send(&'static str, Value),
    /// The body of this paused request, then [`body_was_read`].
    ReadBody(Value),
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

/// Records an event.
pub(super) fn event(message: &Value, record: &mut Record) -> Option<Order> {
    let params = &message["params"];
    let method = message["method"].as_str()?;
    if method == "log.entryAdded" {
        log(params, record);
        return None;
    }
    // A request without a tab is one of the browser itself.
    if !method.starts_with("network.") || params["context"].is_null() {
        return None;
    }
    let request = &params["request"];
    let id = text(&request["request"]);
    match method {
        "network.beforeRequestSent" => {
            // The hops of a redirect have one id, and the hop before ended.
            record.ended.remove(&id);
            if request["bodySize"] == 0 {
                return decide(params, None, record);
            }
            return Some(Order::ReadBody(params.clone()));
        }
        "network.responseStarted" if request["destination"] == "document" => {
            let status = params["response"]["status"].as_u64();
            let status = status.and_then(|status| u16::try_from(status).ok());
            // The page of a redirect is still to come.
            if let Some(status) = status.filter(|status| !matches!(status, 301..=303 | 307 | 308)) {
                record.document_status = Some(status);
            }
        }
        "network.responseCompleted" => {
            record.ended.insert(id, End::Done);
        }
        "network.fetchError" => {
            // A request that the test failed has `NS_ERROR_ABORT`.
            let end = if params["errorText"] == "NS_BINDING_ABORTED" {
                End::Cancelled
            } else {
                End::Failed
            };
            record.ended.insert(id, end);
        }
        _ => {}
    }
    None
}

/// Goes on with a paused request. `reply` is the result of
/// `network.getData`, or `null` when Firefox does not have the body.
pub(super) fn body_was_read(params: &Value, reply: &Value, record: &mut Record) -> Option<Order> {
    let bytes = &reply["bytes"];
    decide(
        params,
        bytes["value"].is_string().then(|| plain(bytes)),
        record,
    )
}

/// The text of a body or of a header.
fn plain(bytes: &Value) -> String {
    let value = text(&bytes["value"]);
    if bytes["type"] != "base64" {
        return value;
    }
    let raw = STANDARD.decode(value).unwrap_or_default();
    String::from_utf8_lossy(&raw).into_owned()
}

/// Records a request, and says what happens to it.
fn decide(params: &Value, body: Option<String>, record: &mut Record) -> Option<Order> {
    let request = &params["request"];
    let id = text(&request["request"]);
    let method = text(&request["method"]);
    let url = text(&request["url"]);
    let rule = record.rule_for(&method, &url);
    let headers = request["headers"].as_array().into_iter().flatten();
    let headers = headers.map(|header| (text(&header["name"]), plain(&header["value"]).into()));
    record.requests.push(Request {
        method,
        url,
        body,
        kind: kind(request).to_owned(),
        headers: Value::Object(headers.collect()),
        network_id: id.clone(),
    });
    if params["isBlocked"] != true {
        return None;
    }
    let mut next = json!({ "request": id });
    let method = match rule {
        PostRule::Send => "network.continueRequest",
        PostRule::Hold => {
            record.held.push(id);
            return None;
        }
        PostRule::Fail => "network.failRequest",
        PostRule::Answer { status, body } => {
            next["statusCode"] = status.into();
            next["reasonPhrase"] = "".into();
            next["headers"] = json!([{
                "name": "content-type",
                "value": { "type": "string", "value": "text/html; charset=utf-8" },
            }]);
            next["body"] = json!({ "type": "string", "value": body });
            "network.provideResponse"
        }
    };
    Some(Order::Send(method, next))
}

/// The kind of a request, with the names of Chromium.
fn kind(request: &Value) -> &'static str {
    match request["destination"].as_str().unwrap_or_default() {
        "document" | "iframe" | "frame" => "Document",
        "style" => "Stylesheet",
        "script" => "Script",
        "image" => "Image",
        "font" => "Font",
        "manifest" => "Manifest",
        "audio" | "video" | "track" => "Media",
        _ => match request["initiatorType"].as_str().unwrap_or_default() {
            "fetch" => "Fetch",
            "xmlhttprequest" => "XHR",
            _ => "Other",
        },
    }
}

fn log(entry: &Value, record: &mut Record) {
    let said = text(&entry["text"]);
    if entry["type"] == "console" {
        let level = match entry["method"].as_str().unwrap_or("log") {
            "warn" => "warning",
            method => method,
        };
        let values = entry["args"].as_array().into_iter().flatten();
        let values: Vec<String> = values.map(|value| console_value(value, &said)).collect();
        record
            .console
            .push(format!("{level}: {}", values.join(" ")));
        return;
    }
    let is_error = entry["level"] == "error";
    let policy = said.starts_with("Content-Security-Policy");
    let level = match entry["level"].as_str().unwrap_or("error") {
        "error" if !policy => "exception",
        "warn" => "warning",
        level => level,
    };
    record.console.push(format!("{level}: {said}"));
    if policy {
        match violation(&said) {
            Some(violation) => record.violations.push(violation),
            // It must not get lost.
            None if is_error => record.violations.push(said),
            None => {}
        }
    }
}

/// A value of a console message, as text. Only the text of the entry has the
/// message of an error.
fn console_value(value: &Value, entry: &str) -> String {
    match (value["type"].as_str().unwrap_or_default(), &value["value"]) {
        ("string", Value::String(value)) => value.clone(),
        ("error", _) => entry.to_owned(),
        ("object", _) => "Object".to_owned(),
        ("array", _) => "Array".to_owned(),
        ("number" | "bigint", Value::String(value)) => value.clone(),
        ("number" | "boolean", value) => value.to_string(),
        (kind, _) => kind.to_owned(),
    }
}

/// `<directive> blocked <what>` from a message about the policy, for example
/// `… blocked a script (script-src-elem) at http://a/x.js from being executed
/// because …`.
fn violation(message: &str) -> Option<String> {
    let mut rest = message;
    let directive = loop {
        let (_, after) = rest.split_once('(')?;
        let (inside, after) = after.split_once(')')?;
        rest = after;
        if inside.contains("-src") && inside.bytes().all(|b| b.is_ascii_lowercase() || b == b'-') {
            break inside;
        }
    };
    let what = rest
        .strip_prefix(" at ")
        .and_then(|rest| rest.split_whitespace().next())
        .unwrap_or("inline content");
    Some(format!("{directive} blocked {what}"))
}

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

    /// The message of the script in the window.
    fn stopped(number: &str, reason: &str) -> Value {
        json!({ "type": "event", "method": "script.message", "params": {
            "channel": "weave", "source": { "realm": "r" },
            "data": { "type": "array", "value": [
                { "type": "string", "value": number }, { "type": "string", "value": reason },
            ] },
        } })
    }

    /// The end of the browser can come before the message or after it. A stopped
    /// request is no problem for the console.
    #[test]
    fn a_stopped_request_is_cancelled_in_each_order_of_the_events() {
        for (method, problem) in [
            ("network.responseCompleted", ""),
            ("network.fetchError", "NS_BINDING_ABORTED"),
            ("network.fetchError", "NS_ERROR_ABORT"),
        ] {
            for (reason, state) in [("", "cancelled"), ("navigation", "not finished")] {
                for first in [true, false] {
                    let mut record = Record::default();
                    let id = "12-0f";
                    event(&sent("1-0f", "GET", "/other", 0, 0), &mut record);
                    event(&sent(id, "GET", "/a", 0, 0), &mut record);
                    let mut both = [stopped("12", reason), ended(method, id, problem)];
                    if !first {
                        both.reverse();
                    }
                    for message in both {
                        event(&message, &mut record);
                    }
                    assert_eq!(
                        record.request_lines(),
                        [
                            "GET http://a/other (not finished)".to_owned(),
                            format!("GET http://a/a ({state})"),
                        ],
                        "{method} {problem} {reason} {first}"
                    );
                    if first {
                        assert_eq!(record.console, Vec::<String>::new());
                    }
                }
            }
        }
        // A request of the browser itself.
        let mut record = Record::default();
        event(&stopped("7", ""), &mut record);
        assert!(record.ended.is_empty());
    }

    fn started(id: &str, status: u16, reason: &str) -> Value {
        json!({ "type": "event", "method": "network.responseStarted", "params": {
            "context": "tab", "request": { "request": id, "url": "http://a/x#y", "destination": "" },
            "response": { "status": status, "statusText": reason },
        } })
    }

    #[test]
    fn a_failed_load_has_one_line() {
        let failed = |problem: &str| {
            let mut message = ended("network.fetchError", "1", problem);
            message["params"]["request"]["url"] = json!("http://a/x#y");
            message
        };
        for (messages, lines) in [
            (
                vec![started("1", 404, "Not Found")],
                vec!["the server responded with a status of 404 (Not Found) http://a/x"],
            ),
            // The test gives no reason.
            (
                vec![started("1", 503, "")],
                vec!["the server responded with a status of 503 (Service Unavailable) http://a/x"],
            ),
            (vec![started("1", 200, "OK")], vec![]),
            (
                vec![failed("NS_ERROR_CONNECTION_REFUSED")],
                vec!["NS_ERROR_CONNECTION_REFUSED http://a/x"],
            ),
            // The connection broke in the body.
            (
                vec![
                    started("1", 200, "OK"),
                    failed("NS_ERROR_NET_PARTIAL_TRANSFER"),
                ],
                vec!["NS_ERROR_NET_PARTIAL_TRANSFER http://a/x"],
            ),
            // The browser does not want the answer, and says why itself.
            (
                vec![
                    started("1", 200, "OK"),
                    failed("NS_ERROR_CORRUPTED_CONTENT"),
                ],
                vec![],
            ),
            (
                vec![
                    started("1", 404, "Not Found"),
                    failed("NS_ERROR_CORRUPTED_CONTENT"),
                ],
                vec!["the server responded with a status of 404 (Not Found) http://a/x"],
            ),
        ] {
            let mut record = Record::default();
            event(&sent("1", "GET", "/x", 0, 0), &mut record);
            for message in &messages {
                event(message, &mut record);
            }
            let lines: Vec<String> = lines
                .iter()
                .map(|line| format!("error: Failed to load resource: {line}"))
                .collect();
            assert_eq!(record.console, lines, "{messages:?}");
        }
    }

    #[test]
    fn a_request_has_the_kind_of_chromium() {
        let kind = |method: &str, destination: &str, initiator: Value, accept: &str| {
            let mut message = sent("1", method, "/#part", 0, 0);
            let request = &mut message["params"]["request"];
            request["destination"] = json!(destination);
            request["initiatorType"] = initiator;
            request["headers"] =
                json!([{ "name": "Accept", "value": { "type": "string", "value": accept } }]);
            let mut record = Record::default();
            event(&message, &mut record);
            let request = record.requests.remove(0);
            assert_eq!(request.url, "http://a/");
            request.kind
        };
        let none = Value::Null;
        assert_eq!(kind("GET", "document", none.clone(), "*/*"), "Document");
        assert_eq!(
            kind("GET", "", json!("fetch"), "text/event-stream"),
            "Fetch"
        );
        assert_eq!(kind("GET", "", json!("xmlhttprequest"), "*/*"), "XHR");
        assert_eq!(kind("GET", "", none.clone(), "text/event-stream"), "XHR");
        assert_eq!(kind("OPTIONS", "", none.clone(), "*/*"), "XHR");
        assert_eq!(kind("POST", "", none.clone(), "*/*"), "Ping");
        assert_eq!(
            kind("POST", "report", none.clone(), "*/*"),
            "CSPViolationReport"
        );
        assert_eq!(kind("GET", "", none, "*/*"), "Other");
    }

    /// Only what a script threw is an exception.
    #[test]
    fn an_error_of_the_browser_is_no_exception() {
        let mut record = Record::default();
        let place = json!({ "callFrames": [] });
        for (said, place) in [
            (
                "Cookie \u{201c}a\u{201d} has been rejected for invalid prefix.",
                Value::Null,
            ),
            (
                "Cross-Origin Request Blocked: The Same Origin Policy",
                Value::Null,
            ),
            ("XML Parsing Error: syntax error", Value::Null),
            ("SyntaxError: missing name", Value::Null),
            ("uncaught exception: text", place.clone()),
            ("Own: mine", place),
        ] {
            let mut message = log("error", said);
            message["params"]["stackTrace"] = place;
            event(&message, &mut record);
        }
        let levels: Vec<&str> = record
            .console
            .iter()
            .map(|line| line.split_once(": ").unwrap().0)
            .collect();
        assert_eq!(
            levels,
            [
                "error",
                "error",
                "error",
                "exception",
                "exception",
                "exception"
            ]
        );
    }

    #[test]
    fn a_line_of_the_console_has_the_level_of_chromium_and_each_value_once() {
        let error = json!({ "type": "error", "value": {} });
        let word = |word: &str| json!({ "type": "string", "value": word });
        for (method, text, args, line) in [
            (
                "error",
                "a Error: b c",
                json!([word("a"), error, word("c")]),
                "error: a Error: b c",
            ),
            ("error", "Error: b", json!([error]), "error: Error: b"),
            (
                "log",
                "",
                json!([
                    { "type": "array", "value": [1, 2] }, { "type": "map", "value": [[1, 2]] },
                    { "type": "set", "value": [] }, { "type": "bigint", "value": "3" },
                    { "type": "number", "value": "NaN" }, { "type": "null" },
                ]),
                "log: Array(2) Map(1) Set(0) 3n NaN null",
            ),
            ("group", "a", json!([word("a")]), "startGroup: a"),
            (
                "groupCollapsed",
                "a",
                json!([word("a")]),
                "startGroupCollapsed: a",
            ),
            ("count", "a: 1", json!([word("a")]), "count: a: 1"),
            ("timeEnd", "a: 1ms", json!([word("a")]), "timeEnd: a: 1ms"),
            (
                "timeLog",
                "a: 1ms b",
                json!([word("a"), word("b")]),
                "log: a: 1ms b",
            ),
            ("assert", "", json!([]), "assert: console.assert"),
        ] {
            let mut record = Record::default();
            let message = json!({ "type": "event", "method": "log.entryAdded", "params": {
                "type": "console", "level": "info", "method": method, "text": text, "args": args,
            } });
            event(&message, &mut record);
            assert_eq!(record.console, [line]);
        }
    }

    #[test]
    fn each_directive_has_the_form_of_chromium() {
        let policy = "because it violates the following directive: ";
        for (text, form) in [
            (
                "blocked the loading of a resource (form-action) at http://a/f?b#c",
                "form-action blocked http://a/f?b",
            ),
            (
                "blocked the loading of a resource (base-uri) at http://a/",
                "base-uri blocked http://a/",
            ),
            (
                "blocked the loading of a resource (frame-ancestors) at http://a:1/b/c",
                "frame-ancestors blocked http://a:1/",
            ),
            (
                "blocked the loading of a resource (img-src) at data:image/png,a://b/c",
                "img-src blocked data",
            ),
            (
                "blocked the loading of a resource (connect-src) at blob:http://a/b",
                "connect-src blocked blob",
            ),
            (
                "blocked a JavaScript eval (script-src) from being executed",
                "script-src blocked inline content",
            ),
        ] {
            let text = format!("{PAGE}{text} {policy}\u{201c}default-src 'none'\u{201d}");
            assert_eq!(violation(&text), [form]);
        }
        // These have no name in brackets. Firefox closes them with the wrong
        // mark.
        for (text, directive, form) in [
            (
                "blocked assigning to an injection sink",
                "require-trusted-types-for \u{2019}script\u{2019}",
                "require-trusted-types-for blocked inline content",
            ),
            (
                "blocked creating a Trusted Types policy",
                "trusted-types",
                "trusted-types blocked inline content",
            ),
        ] {
            let text = format!("{PAGE}{text} {policy}\u{201c}{directive}\u{201c}");
            assert_eq!(violation(&text), [form]);
        }
    }

    #[test]
    fn a_body_that_is_missing_has_a_line() {
        let mut record = Record::default();
        let Some(Order::ReadBody(params)) = event(&sent("1", "POST", "/a", 3, 0), &mut record)
        else {
            panic!("the body is read first");
        };
        body_was_read(&params, &Value::Null, &mut record);
        assert_eq!(
            record.console,
            ["error: Firefox did not give the body of POST http://a/a (3 bytes)"]
        );
        assert_eq!(record.requests[0].body, None);
    }
}
