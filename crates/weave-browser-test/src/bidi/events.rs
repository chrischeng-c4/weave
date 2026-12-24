//! The events of BiDi: what they add to the record, and what a paused request
//! needs.

use axum::http::StatusCode;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};

use crate::record::{Body, End, Paused, PostRule, Record, Request};

/// What an event needs next.
#[derive(Debug, PartialEq)]
pub(super) enum Order {
    /// A command. Nobody waits for its answer.
    Send(&'static str, Value),
    /// The body of this paused request, then [`body_was_read`].
    ReadBody(Value),
    /// The failure of this request, as if the server cannot be reached. The
    /// value is the parameters of `network.failRequest`.
    Fail(Value),
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

/// Records an event. Call [`next`] after it.
pub(super) fn event(message: &Value, record: &mut Record) -> Option<Order> {
    let params = &message["params"];
    let method = message["method"].as_str()?;
    match method {
        "log.entryAdded" => {
            log(params, record);
            return None;
        }
        "script.message" => {
            stopped(params, record);
            return None;
        }
        _ => {}
    }
    // A request without a tab is one of the browser itself.
    if !method.starts_with("network.") || params["context"].is_null() {
        return None;
    }
    let id = text(&params["request"]["request"]);
    // Chromium does not report it as a request, and no rule is for it.
    if is_web_socket(&params["request"]) {
        let goes_on = method == "network.beforeRequestSent" && params["isBlocked"] == true;
        return goes_on.then(|| Order::Send("network.continueRequest", json!({ "request": id })));
    }
    match method {
        "network.beforeRequestSent" => return paused(params, &id, record),
        "network.responseStarted" => answer(params, id, record),
        "network.responseCompleted" => end(id, End::Done, record),
        "network.fetchError" => failed(params, id, record),
        _ => {}
    }
    None
}

/// A service worker saw the request, and then the server could not be reached.
/// Firefox starts it again with the same id, and its first end can come later. The
/// page sent it once. No redirect follows a failure, so this is no next hop.
fn started_again(request: &Value, id: &str, record: &Record) -> Option<Order> {
    let mut sent = record.requests.iter().rev();
    let before = sent.find(|sent| sent.network_id == id)?;
    if request["method"] != before.method.as_str() || url_of(request) != before.url {
        return None;
    }
    let next = json!({ "request": id });
    if record.refused.contains(id) {
        return Some(Order::Fail(next));
    }
    let failed = matches!(record.ended.get(id), Some(End::Failed));
    failed.then_some(Order::Send("network.continueRequest", next))
}

/// Takes a request that is on its way.
fn paused(params: &Value, id: &str, record: &mut Record) -> Option<Order> {
    if params["isBlocked"] == true
        && let Some(order) = started_again(&params["request"], id, record)
    {
        return Some(order);
    }
    // The hops of a redirect have one id, and the hop before ended.
    record.ended.remove(id);
    record.answered.remove(id);
    // Each request to the network pauses. The others have their answer already,
    // for example a stylesheet in the memory. Chromium does not report them.
    if params["isBlocked"] != true {
        return None;
    }
    let request = &params["request"];
    // The policy can block a frame. Firefox reports its request all the same,
    // and then its end. The answer about its body comes after that.
    let ask = request["bodySize"] != 0
        || matches!(
            request["destination"].as_str(),
            Some("iframe" | "frame" | "object" | "embed")
        );
    if !ask && record.paused.is_empty() {
        return decide(params, None, record);
    }
    record.paused.push_back(Paused {
        event: params.clone(),
        body: if ask { Body::Asked } else { Body::Is(None) },
    });
    ask.then(|| Order::ReadBody(params.clone()))
}

/// The headers of an answer are there.
fn answer(params: &Value, id: String, record: &mut Record) {
    let status = params["response"]["status"].as_u64();
    let Some(status) = status.and_then(|status| u16::try_from(status).ok()) else {
        return;
    };
    // The page of a redirect is still to come. A copy has its own status.
    let is_page = params["request"]["destination"] == "document";
    let is_other = matches!(status, 301..=303 | 307 | 308) || record.copies.contains(&id);
    if is_page && !is_other {
        record.document_status = Some(status);
    }
    if status >= 400 {
        let mut reason = text(&params["response"]["statusText"]);
        if reason.is_empty() {
            name_of(status).clone_into(&mut reason);
        }
        let problem = format!("the server responded with a status of {status} ({reason})");
        load_failed(params, &problem, record);
    }
    record.answered.insert(id);
}

fn failed(params: &Value, id: String, record: &mut Record) {
    // A paused request does not end, also when the page stops it. This one
    // never paused: the policy blocked it.
    let blocked = |paused: &Paused| paused.event["request"]["request"] == *id;
    if let Some(at) = record.paused.iter().position(blocked) {
        if matches!(record.paused[at].body, Body::Asked) {
            record.paused[at].body = Body::Blocked;
        } else {
            record.paused.remove(at);
        }
        return;
    }
    // It started again, and the first failure has its line.
    if matches!(record.ended.get(&id), Some(End::Failed)) {
        return;
    }
    let problem = text(&params["errorText"]);
    // The page stopped it, or the page was left. Only the message for
    // [`stopped`] says which one, and it comes for each of them.
    if problem == "NS_BINDING_ABORTED" {
        if let Some(end) = record.early.remove(number_of(&id)) {
            record.ended.insert(id, end);
        }
        return;
    }
    // The browser shows a page about it. Chromium writes no line then.
    let is_page = kind(&params["request"]) == "Document";
    // Chromium says nothing when it refuses an answer that is there, for
    // example for its type.
    let network = !record.answered.contains(&id) || problem.starts_with("NS_ERROR_NET_");
    if network && !is_page && !is_stopped(&id, record) {
        load_failed(params, &problem, record);
    }
    end(id, End::Failed, record);
}

/// Whether [`stopped`] knows the end of the request. No other event does.
fn is_stopped(id: &str, record: &Record) -> bool {
    matches!(record.ended.get(id), Some(End::Cancelled | End::Left))
}

fn end(id: String, end: End, record: &mut Record) {
    if !is_stopped(&id, record) {
        record.ended.insert(id, end);
    }
}

/// The name that Chromium gives a status without a text. Some are older or newer
/// than those of the crate `http`.
fn name_of(status: u16) -> &'static str {
    match status {
        413 => "Request Entity Too Large",
        414 => "Request-URI Too Long",
        416 => "Requested Range Not Satisfiable",
        418 => "Invalid XPrivet Token",
        422 => "Unprocessable Content",
        510 => "Not Extended (Obsoleted)",
        _ => StatusCode::from_u16(status)
            .ok()
            .and_then(|status| status.canonical_reason())
            .unwrap_or_default(),
    }
}

/// Firefox has no line in the console for a load that failed. This is the one
/// of Chromium.
fn load_failed(params: &Value, problem: &str, record: &mut Record) {
    let url = url_of(&params["request"]);
    record
        .console
        .push(format!("error: Failed to load resource: {problem} {url}"));
}

/// The message of the script [`super::WATCH`]: the number of a request that was
/// stopped, and the reason. Or the number of a page that is a copy, `copy`, and
/// its status.
fn stopped(params: &Value, record: &mut Record) {
    let values = &params["data"]["value"];
    let (number, reason) = (text(&values[0]["value"]), text(&values[1]["value"]));
    let sent = record.requests.iter().rev();
    let sent = sent.map(|request| request.network_id.clone());
    let paused = record.paused.iter();
    let paused = paused.map(|paused| text(&paused.event["request"]["request"]));
    // The number is the first part of the id.
    let mut all = sent.chain(paused);
    let id = all.find(|id| number_of(id) == number);
    if reason == "copy" {
        if let Some(id) = id {
            let status = values[2]["value"].as_u64();
            record.document_status = status.and_then(|status| u16::try_from(status).ok());
            record.copies.insert(id);
        }
        return;
    }
    let end = if reason == "navigation" {
        End::Left
    } else {
        End::Cancelled
    };
    match id {
        Some(id) => record.ended.insert(id, end),
        // Its event can still come. Or it is one of the browser itself.
        None => record.early.insert(number, end),
    };
}

/// The first part of an id. The window knows only this one.
fn number_of(id: &str) -> &str {
    id.split('-').next().unwrap_or(id)
}

/// Goes on with a paused request. `reply` is the result of
/// `network.getData`, or `null` when Firefox does not have the body. Call
/// [`next`] after it.
pub(super) fn body_was_read(params: &Value, reply: &Value, record: &mut Record) -> Option<Order> {
    let bytes = &reply["bytes"];
    let request = &params["request"];
    // The hops of a redirect have one id. Firefox gives the body of the first
    // one for each of them.
    let has_body = bytes["value"].is_string() && request["bodySize"] != 0;
    let body = has_body.then(|| plain(bytes));
    let same = |paused: &Paused| paused.event["request"]["request"] == request["request"];
    let at = record.paused.iter().position(same);
    if at.is_some_and(|at| matches!(record.paused[at].body, Body::Blocked)) {
        record.paused.remove(at?);
        return None;
    }
    if let (None, Some(size @ 1..)) = (&body, request["bodySize"].as_u64()) {
        record.console.push(format!(
            "error: Firefox did not give the body of {} {} ({size} bytes)",
            text(&request["method"]),
            url_of(request),
        ));
    }
    let Some(at) = at else {
        return decide(params, body, record);
    };
    record.paused[at].body = Body::Is(body);
    next(record)
}

/// What the next paused request needs, when it waits for nothing any more.
pub(super) fn next(record: &mut Record) -> Option<Order> {
    while let Some(Body::Is(body)) = record.paused.front_mut().map(|first| &mut first.body) {
        let body = body.take();
        let first = record.paused.pop_front()?;
        // A held request needs nothing, and the one after it can go on.
        if let Some(order) = decide(&first.event, body, record) {
            return Some(order);
        }
    }
    None
}

/// The URL without its fragment, which is not a part of the request.
fn url_of(request: &Value) -> String {
    let url = request["url"].as_str().unwrap_or_default();
    url.split('#').next().unwrap_or_default().to_owned()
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
    let url = url_of(request);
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
    let mut next = json!({ "request": id });
    let method = match rule {
        PostRule::Send => "network.continueRequest",
        PostRule::Hold => {
            record.held.push(id);
            return None;
        }
        PostRule::Fail => {
            record.refused.insert(id);
            return Some(Order::Fail(next));
        }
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

/// The value of a header, or nothing.
fn header(request: &Value, name: &str) -> String {
    let mut headers = request["headers"].as_array().into_iter().flatten();
    let found = headers.find(|header| text(&header["name"]).eq_ignore_ascii_case(name));
    found.map_or_else(String::new, |header| plain(&header["value"]))
}

/// A script cannot set this header, so no other request has it.
fn is_web_socket(request: &Value) -> bool {
    !header(request, "sec-websocket-key").is_empty()
}

/// The kind of a request, with the names of Chromium.
fn kind(request: &Value) -> &'static str {
    match request["destination"].as_str().unwrap_or_default() {
        "document" | "iframe" | "frame" | "object" | "embed" => return "Document",
        "style" => return "Stylesheet",
        "script" => return "Script",
        "image" => return "Image",
        "font" => return "Font",
        "manifest" => return "Manifest",
        "audio" | "video" | "track" => return "Media",
        "report" => return "CSPViolationReport",
        _ => {}
    }
    if header(request, "sec-purpose") == "prefetch" {
        return "Fetch";
    }
    match (
        request["initiatorType"].as_str().unwrap_or_default(),
        request["method"].as_str().unwrap_or_default(),
    ) {
        ("fetch", _) => "Fetch",
        ("xmlhttprequest", _) => "XHR",
        // Firefox has no name for the next three. The last one is a beacon,
        // the first one asks if a request to another origin is allowed.
        ("", "OPTIONS") => "XHR",
        ("", "GET") if header(request, "accept") == "text/event-stream" => "XHR",
        ("", "POST") => "Ping",
        _ => "Other",
    }
}

fn log(entry: &Value, record: &mut Record) {
    if entry["type"] == "console" {
        // Chromium writes nothing for a call without a value.
        let is_plain = matches!(
            entry["method"].as_str(),
            Some("log" | "debug" | "info" | "warn" | "error")
        );
        let is_empty = entry["args"].as_array().is_some_and(Vec::is_empty);
        if !(is_plain && is_empty) {
            record.console.push(console_line(entry));
        }
        return;
    }
    let said = text(&entry["text"]);
    let is_error = entry["level"] == "error";
    let policy = said.starts_with("Content-Security-Policy");
    let only_reports = said.contains("(Report-Only policy)");
    let level = match entry["level"].as_str().unwrap_or("error") {
        "error" if policy && only_reports => "info",
        "error" if !policy && is_exception(entry, &said) => "exception",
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

/// Whether a script threw this error. The other errors are those of the
/// browser, for example about a cookie. They have no place in a script. An
/// error of the syntax has none either, but it has the name of its class.
fn is_exception(entry: &Value, said: &str) -> bool {
    let class = said.split_once(": ").map_or("", |(class, _)| class);
    !entry["stackTrace"].is_null()
        || class.ends_with("Error") && class.bytes().all(|byte| byte.is_ascii_alphanumeric())
}

/// `<level>: <values>`, with the levels of Chromium.
fn console_line(entry: &Value) -> String {
    let said = text(&entry["text"]);
    let method = entry["method"].as_str().unwrap_or("log");
    let level = match method {
        "warn" => "warning",
        "group" => "startGroup",
        "groupCollapsed" => "startGroupCollapsed",
        "timeLog" => "log",
        method => method,
    };
    // For example a timer that does not exist.
    if entry["level"] == "warn" && method != "warn" {
        return format!("warning: {said}");
    }
    // The values of these have only the label.
    if matches!(method, "count" | "timeEnd" | "timeLog") {
        return format!("{level}: {said}");
    }
    let values = entry["args"].as_array().map_or(&[][..], Vec::as_slice);
    // An error has its message only in the text of the entry.
    let line = match values {
        [] if matches!(method, "assert" | "group" | "groupCollapsed" | "trace") => {
            format!("console.{method}")
        }
        values if values.iter().any(|value| value["type"] == "error") => said,
        values => {
            let values: Vec<String> = values.iter().map(console_value).collect();
            values.join(" ")
        }
    };
    format!("{level}: {line}")
}

/// A value of a console message, as text.
fn console_value(value: &Value) -> String {
    let content = &value["value"];
    let count = content.as_array().map_or(0, Vec::len);
    match value["type"].as_str().unwrap_or_default() {
        "string" | "number" if content.is_string() => text(content),
        "bigint" => format!("{}n", text(content)),
        "number" | "boolean" => content.to_string(),
        "object" => "Object".to_owned(),
        "array" => format!("Array({count})"),
        "map" => format!("Map({count})"),
        "set" => format!("Set({count})"),
        "nodelist" => format!("NodeList({count})"),
        "htmlcollection" => format!("HTMLCollection({count})"),
        "promise" => "Promise".to_owned(),
        "window" => "Window".to_owned(),
        "weakmap" => "WeakMap".to_owned(),
        "weakset" => "WeakSet".to_owned(),
        "regexp" => format!("/{}/{}", text(&content["pattern"]), text(&content["flags"])),
        "date" => text(content),
        "node" => node(content),
        kind => kind.to_owned(),
    }
}

/// A node as Chromium writes it: `p#id.class`, `#text` or `#document`.
fn node(content: &Value) -> String {
    let named = |name: &str, mark: char| {
        let value = text(&content["attributes"][name]);
        let words: Vec<String> = value.split_whitespace().map(str::to_owned).collect();
        words.iter().map(|word| format!("{mark}{word}")).collect()
    };
    match content["nodeType"].as_u64() {
        Some(3) => "#text".to_owned(),
        Some(8) => "#comment".to_owned(),
        Some(9) => "#document".to_owned(),
        Some(11) => "#document-fragment".to_owned(),
        _ => {
            let (id, classes): (String, String) = (named("id", '#'), named("class", '.'));
            text(&content["localName"]) + &id + &classes
        }
    }
}

/// The directives of a policy that can block something.
const DIRECTIVES: [&str; 23] = [
    "base-uri",
    "child-src",
    "connect-src",
    "default-src",
    "fenced-frame-src",
    "font-src",
    "form-action",
    "frame-ancestors",
    "frame-src",
    "img-src",
    "manifest-src",
    "media-src",
    "object-src",
    "prefetch-src",
    "require-trusted-types-for",
    "script-src",
    "script-src-attr",
    "script-src-elem",
    "style-src",
    "style-src-attr",
    "style-src-elem",
    "trusted-types",
    "worker-src",
];

fn directive(name: &str) -> Option<&'static str> {
    DIRECTIVES.into_iter().find(|known| *known == name)
}

/// The part of a URL that Chromium reports: no fragment, only the scheme of a
/// URL that is not of a server, and only the origin of a page that has this one
/// in a frame.
fn blocked<'a>(directive: &str, url: &'a str) -> &'a str {
    let url = url.split('#').next().unwrap_or(url);
    let Some((scheme, rest)) = url.split_once("://").filter(|(s, _)| !s.contains(':')) else {
        return url.split(':').next().unwrap_or(url);
    };
    match rest.find('/') {
        Some(at) if directive == "frame-ancestors" => &url[..scheme.len() + 3 + at + 1],
        _ => url,
    }
}

/// `<directive> blocked <what>` from a message about the policy, for example
/// `… blocked a script (script-src-elem) at http://a/x.js from being executed
/// because …`. A message without a name in brackets has only the directive of
/// the policy: `… because it violates the following directive: “trusted-types
/// a“`.
fn violation(message: &str) -> Option<String> {
    let mut rest = message;
    while let Some((_, after)) = rest.split_once('(') {
        let Some((inside, after)) = after.split_once(')') else {
            break;
        };
        rest = after;
        if let Some(directive) = directive(inside) {
            let url = rest.strip_prefix(" at ");
            let url = url.and_then(|rest| rest.split_whitespace().next());
            let what = url.map_or("inline content", |url| blocked(directive, url));
            return Some(format!("{directive} blocked {what}"));
        }
    }
    let (_, policy) = message.split_once("the following directive: \u{201c}")?;
    let name = policy.split([' ', '\u{201c}', '\u{201d}']).next()?;
    directive(name).map(|directive| format!("{directive} blocked inline content"))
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
            Order::Fail(params) => Some(("network.failRequest", params)),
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
        // Firefox alone does not say who stopped a request.
        assert!(record.cancelled().is_empty());
        event(&stopped("3", ""), &mut record);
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
                        if reason == "navigation" {
                            assert!(record.cancelled().is_empty(), "not for a moment");
                        }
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
        // The message can come before the request too.
        let mut record = Record::default();
        event(&stopped("12", ""), &mut record);
        event(&sent("12-0f", "GET", "/a", 0, 0), &mut record);
        let end = ended("network.fetchError", "12-0f", "NS_BINDING_ABORTED");
        event(&end, &mut record);
        assert_eq!(record.request_lines(), ["GET http://a/a (cancelled)"]);
        // A request of the browser itself.
        let mut record = Record::default();
        event(&stopped("7", ""), &mut record);
        assert!(record.ended.is_empty());
    }

    /// The two events come from two places, so each one can be first.
    #[test]
    fn a_copy_has_its_own_status_in_each_order_of_the_events() {
        for first in [true, false] {
            let mut record = Record::default();
            event(&sent("12-0f", "GET", "/", 0, 0), &mut record);
            let mut copy = stopped("12", "copy");
            let data = copy["params"]["data"]["value"].as_array_mut().unwrap();
            data.push(json!({ "type": "number", "value": 200 }));
            let mut answer = started("12-0f", 304, "Not Modified");
            answer["params"]["request"]["destination"] = json!("document");
            let mut both = [copy, answer];
            if !first {
                both.reverse();
            }
            for message in both {
                event(&message, &mut record);
            }
            assert_eq!(record.document_status, Some(200));
            assert_eq!(record.request_lines(), ["GET http://a/ (not finished)"]);
        }
    }

    #[test]
    fn a_web_socket_goes_on_and_is_not_recorded() {
        let mut record = Record::default();
        record.paths.insert("/a".to_owned(), PostRule::Hold);
        let key = json!([
            { "name": "Sec-WebSocket-Key", "value": { "type": "string", "value": "x==" } },
        ]);
        let mut message = sent("1", "GET", "/a", 0, 0);
        message["params"]["request"]["headers"] = key.clone();
        assert_eq!(
            event(&message, &mut record),
            Some(Order::Send(
                "network.continueRequest",
                json!({ "request": "1" })
            ))
        );
        let mut answer = started("1", 404, "Not Found");
        answer["params"]["request"]["headers"] = key;
        assert_eq!(event(&answer, &mut record), None);
        assert!(record.requests.is_empty() && record.console.is_empty());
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

    /// Firefox starts it again by itself, with the same id. It is one request. The
    /// second start can come before the end of the first one, and after it.
    #[test]
    fn a_failed_request_that_starts_again_is_one_request() {
        let start = sent("1", "POST", "/x", 0, 0);
        let mut refused = ended("network.fetchError", "1", "NS_ERROR_CONNECTION_REFUSED");
        refused["params"]["request"]["url"] = json!("http://a/x");
        for (order, messages) in [
            ("before", [&start, &refused, &refused]),
            ("after", [&refused, &start, &refused]),
        ] {
            let mut record = Record {
                rule: PostRule::Fail,
                ..Record::default()
            };
            let fail = || Some(Order::Fail(json!({ "request": "1" })));
            assert_eq!(event(&start, &mut record), fail());
            // The rule of the test can be another one by now.
            record.rule = PostRule::Send;
            for message in messages {
                let next = event(message, &mut record);
                assert_eq!(next, (*message == start).then(fail).flatten());
            }
            assert_eq!(record.requests.len(), 1, "{order}");
            assert_eq!(record.console.len(), 1, "{order}: {:?}", record.console);
        }
    }

    /// The server itself cannot be reached. The second start can reach it.
    #[test]
    fn a_request_that_starts_again_can_still_get_an_answer() {
        let mut record = Record::default();
        event(&sent("1", "GET", "/x", 0, 0), &mut record);
        event(
            &ended("network.fetchError", "1", "NS_ERROR_CONNECTION_REFUSED"),
            &mut record,
        );
        // This rule is for the next request, not for this one.
        record.rule = PostRule::Fail;
        record.paths.insert("/x".to_owned(), PostRule::Fail);
        let goes_on = Order::Send("network.continueRequest", json!({ "request": "1" }));
        assert_eq!(
            event(&sent("1", "GET", "/x", 0, 0), &mut record),
            Some(goes_on)
        );
        event(&ended("network.responseCompleted", "1", ""), &mut record);
        assert_eq!(record.requests.len(), 1);
        assert!(record.ended.get("1") == Some(&crate::record::End::Done));
    }

    #[test]
    fn a_page_that_cannot_be_loaded_has_no_line() {
        for destination in ["document", "iframe"] {
            let mut record = Record::default();
            let mut message = ended("network.fetchError", "1", "NS_ERROR_CONNECTION_REFUSED");
            message["params"]["request"]["destination"] = json!(destination);
            event(&message, &mut record);
            assert!(record.console.is_empty());
        }
    }

    /// Firefox has one body for all hops of a redirect.
    #[test]
    fn a_hop_without_a_body_does_not_get_the_one_before() {
        let mut record = Record::default();
        let mut hop = sent("1", "GET", "/there", 0, 1);
        hop["params"]["request"]["destination"] = json!("iframe");
        let Some(Order::ReadBody(params)) = event(&hop, &mut record) else {
            panic!("a frame waits");
        };
        let reply = json!({ "bytes": { "type": "string", "value": "a=1" } });
        body_was_read(&params, &reply, &mut record);
        assert_eq!(record.requests[0].body, None);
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
        // These wait for the answer about their body.
        for destination in ["object", "embed", "iframe"] {
            let request = json!({ "destination": destination });
            assert_eq!(super::kind(&request), "Document");
        }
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
            ("group", "", json!([]), "startGroup: console.group"),
            ("trace", "", json!([]), "trace: console.trace"),
            (
                "log",
                "",
                json!([
                    { "type": "regexp", "value": { "pattern": "a", "flags": "g" } },
                    { "type": "node", "value": { "nodeType": 1, "localName": "p",
                        "attributes": { "id": "b", "class": "c  d" } } },
                    { "type": "node", "value": { "nodeType": 3 } },
                    { "type": "symbol" },
                ]),
                "log: /a/g p#b.c.d #text symbol",
            ),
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
    fn a_level_is_the_one_of_chromium() {
        let mut record = Record::default();
        let mut empty = log("info", "");
        empty["params"]["type"] = json!("console");
        empty["params"]["method"] = json!("log");
        empty["params"]["args"] = json!([]);
        event(&empty, &mut record);
        assert!(record.console.is_empty(), "no value, no line");
        let mut timer = log("warn", "Timer \u{201c}a\u{201d} doesn\u{2019}t exist.");
        timer["params"]["type"] = json!("console");
        timer["params"]["method"] = json!("timeEnd");
        timer["params"]["args"] = json!([{ "type": "string", "value": "a" }]);
        event(&timer, &mut record);
        let report = "Content-Security-Policy: (Report-Only policy) The page\u{2019}s settings \
                      would block the loading of a resource (img-src) at http://a/b because";
        event(&log("error", report), &mut record);
        assert!(record.console[0].starts_with("warning: Timer"));
        assert!(record.console[1].starts_with("info: Content-Security-Policy"));
        assert_eq!(record.violations, ["img-src blocked http://a/b"]);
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
