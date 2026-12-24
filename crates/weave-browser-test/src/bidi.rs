//! The driver of Firefox: the commands of WebDriver BiDi.

mod events;
mod firefox;
mod keys;
mod socket;
mod value;

use std::path::PathBuf;
use std::sync::MutexGuard;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::time::Instant;

use crate::process::Process;
use crate::record::Record;
use socket::Socket;

/// How long a command can take.
const LIMIT: Duration = Duration::from_secs(20);

const EVENTS: [&str; 5] = [
    "log.entryAdded",
    "network.beforeRequestSent",
    "network.fetchError",
    "network.responseCompleted",
    "network.responseStarted",
];

/// Gives the page the focus. A new headless window does not have it, and
/// `browsingContext.activate` does not change that.
const FOCUS: &str = "Services.focus.activeWindow = window; gBrowser.selectedBrowser.focus();";

/// The size of the bodies that Firefox keeps, in bytes. It is the largest value
/// that Firefox takes.
const BODIES: u32 = 200_000_000;

/// How long the page can take to draw.
const FRAME: Duration = Duration::from_secs(1);

/// How long a text can take to the field.
const INPUT: Duration = Duration::from_secs(5);

/// The input method of the tests, in the window around the page.
const METHOD: &str = "window.weaveMethod ??= \
     Cc['@mozilla.org/text-input-processor;1'].createInstance(Ci.nsITextInputProcessor)";

/// Says which requests were stopped, and why.
///
/// BiDi has no event for a paused request that the page stops, and it says that
/// a closed `EventSource` completed. The status of the channel shows both. No
/// event tells that it changed, so a timer looks. A request that the test
/// failed has the same status, but also the reason of BiDi.
const WATCH: &str = "send => { \
    const open = new Set(); \
    const look = channel => { \
        if (![Cr.NS_BINDING_ABORTED, Cr.NS_ERROR_ABORT].includes(channel.status)) return; \
        open.delete(channel); \
        if (channel.loadInfo.requestBlockingReason \
            === Ci.nsILoadInfo.BLOCKING_REASON_WEBDRIVER_BIDI) return; \
        send([String(ChannelWrapper.get(channel).id), channel.canceledReason]); \
    }; \
    window.weaveWatch = { observe(channel, topic) { \
        channel.QueryInterface(Ci.nsIHttpChannel); \
        if (topic === 'http-on-opening-request') open.add(channel); \
        else if (open.has(channel)) { look(channel); open.delete(channel); } \
    } }; \
    for (const topic of ['http-on-opening-request', 'http-on-stop-request']) \
        Services.obs.addObserver(window.weaveWatch, topic); \
    setInterval(() => open.forEach(look), 10); \
}";

/// The world of `eval` when the scripts of the page are off. A callback runs
/// there, and in the page it does not.
const WORLD: &str = "weave-eval";

/// Gives [`WORLD`] the names that the page has: the values on `window`, and the
/// elements that have an `id`. It stands before each expression and works once
/// for each page.
const NAMES: &str = "if (!globalThis.weaveNames) { \
    globalThis.weaveNames = true; \
    const page = window.wrappedJSObject; \
    for (const name of Object.keys(page)) if (!(name in window)) window[name] = page[name]; \
    Object.setPrototypeOf(globalThis, new Proxy(Object.getPrototypeOf(globalThis), { \
        has: (own, name) => name in own || name in page, \
        get: (own, name) => name in own ? own[name] : page[name], \
    })); \
} ";

/// One tab of a Firefox of its own. Dropping it stops the browser.
pub(crate) struct Bidi {
    socket: Socket,
    /// The id of the tab.
    context: String,
    /// The id of the window around the tab, which has more rights.
    window: String,
    /// Whether the scripts of the page are off.
    scripts_off: AtomicBool,
    _browser: Process,
}

/// The first tab of a scope: `content` for the page, or `chrome` for the
/// window around it, which has more rights.
async fn first_tab(socket: &Socket, scope: &str) -> Result<String, String> {
    let tree = socket
        .call(
            "browsingContext.getTree",
            json!({ "maxDepth": 0, "moz:scope": scope }),
        )
        .await?;
    tree["contexts"][0]["context"]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| format!("Firefox has no tab in the scope `{scope}`"))
}

/// The value that a script gave, or the text of what it threw.
fn value_of(mut done: Value) -> Result<Value, String> {
    if done["type"] == "exception" {
        return Err(done["exceptionDetails"]["text"]
            .as_str()
            .unwrap_or("an exception")
            .to_owned());
    }
    Ok(done["result"].take())
}

impl Bidi {
    pub(crate) async fn start() -> Self {
        let (browser, address) = firefox::launch().await;
        match Self::connect(&address).await {
            Ok((socket, context, window)) => Self {
                socket,
                context,
                window,
                scripts_off: AtomicBool::new(false),
                _browser: browser,
            },
            Err(problem) => panic!("{problem}"),
        }
    }

    async fn connect(address: &str) -> Result<(Socket, String, String), String> {
        let socket = Socket::connect(address, LIMIT).await?;
        socket
            .call("session.new", json!({ "capabilities": {} }))
            .await?;
        let context = first_tab(&socket, "content").await?;
        let window = first_tab(&socket, "chrome").await?;
        Ok((socket, context, window))
    }

    /// Gives the page the focus and waits until it has it.
    pub(crate) async fn prepare(&self) -> Result<(), String> {
        let tab = json!([self.context]);
        let watch = json!({
            "functionDeclaration": WATCH,
            "target": { "context": self.window },
            "arguments": [{ "type": "channel", "value": { "channel": "weave" } }],
            "awaitPromise": false,
        });
        let watch = self.socket.call("script.callFunction", watch).await?;
        value_of(watch)?;
        for (method, params) in [
            (
                "session.subscribe",
                json!({ "events": EVENTS, "contexts": tab }),
            ),
            ("session.subscribe", json!({ "events": ["script.message"] })),
            // The bodies of the requests. Without it Firefox does not keep them.
            (
                "network.addDataCollector",
                json!({ "dataTypes": ["request"], "maxEncodedDataSize": BODIES, "contexts": tab }),
            ),
            // Every request pauses, and the socket task decides about it.
            (
                "network.addIntercept",
                json!({ "phases": ["beforeRequestSent"], "contexts": tab }),
            ),
        ] {
            self.socket.call(method, params).await?;
        }
        self.evaluate(&self.window, FOCUS).await?;
        let end = Instant::now() + Duration::from_secs(5);
        while self.eval("document.hasFocus()").await? != true {
            if Instant::now() > end {
                return Err("the page of Firefox did not get the focus".to_owned());
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        Ok(())
    }

    /// The result of an expression, as a value of BiDi.
    async fn evaluate(&self, context: &str, expression: &str) -> Result<Value, String> {
        self.evaluate_in(json!({ "context": context }), expression)
            .await
    }

    async fn evaluate_in(&self, target: Value, expression: &str) -> Result<Value, String> {
        let done = self
            .socket
            .call(
                "script.evaluate",
                json!({ "expression": expression, "target": target, "awaitPromise": true }),
            )
            .await?;
        value_of(done)
    }

    /// One command gives the whole value. With a second one, the page could
    /// leave between the two.
    pub(crate) async fn eval(&self, expression: &str) -> Result<Value, String> {
        let result = if self.scripts_off.load(Ordering::Relaxed) {
            let world = json!({ "context": self.context, "sandbox": WORLD });
            let expression = format!("{NAMES}{expression}");
            self.evaluate_in(world, &expression).await?
        } else {
            self.evaluate(&self.context, expression).await?
        };
        value::json_of(&result)
    }

    pub(crate) async fn run_before_load(&self, script: &str) -> Result<(), String> {
        // An indirect `eval` runs the text as a script of its own, so that its
        // `var` and its functions are globals. The policy of the page does not
        // apply yet.
        let declaration = format!("() => {{ (0, eval)({}); }}", Value::from(script));
        self.socket
            .call(
                "script.addPreloadScript",
                json!({
                    "functionDeclaration": declaration,
                    "contexts": [self.context],
                }),
            )
            .await?;
        Ok(())
    }

    pub(crate) async fn set_viewport(&self, width: u32, height: u32) -> Result<(), String> {
        self.socket
            .call(
                "browsingContext.setViewport",
                json!({
                    "context": self.context,
                    "viewport": { "width": width, "height": height },
                    "devicePixelRatio": 1,
                }),
            )
            .await?;
        Ok(())
    }

    // `interactive` and not `none`: only then a server that cannot be reached
    // is an error of the command.
    pub(crate) async fn goto(&self, url: &str) -> Result<(), String> {
        self.socket
            .call(
                "browsingContext.navigate",
                json!({ "context": self.context, "url": url, "wait": "interactive" }),
            )
            .await?;
        Ok(())
    }

    pub(crate) async fn reload(&self) -> Result<(), String> {
        self.socket
            .call(
                "browsingContext.reload",
                json!({ "context": self.context, "wait": "interactive" }),
            )
            .await?;
        Ok(())
    }

    async fn perform(&self, actions: Value) -> Result<(), String> {
        self.socket
            .call(
                "input.performActions",
                json!({ "context": self.context, "actions": actions }),
            )
            .await?;
        Ok(())
    }

    /// It does not fail: the page can leave, and a page that draws nothing has
    /// no callback to wait for.
    pub(crate) async fn wait_for_frame(&self) {
        let frame = self.eval("new Promise(done => requestAnimationFrame(() => done(true)))");
        let _ = tokio::time::timeout(FRAME, frame).await;
    }

    pub(crate) async fn click(&self, point: &Value) -> Result<(), String> {
        self.perform(json!([{
            "type": "pointer",
            "id": "mouse",
            "parameters": { "pointerType": "mouse" },
            "actions": [
                { "type": "pointerMove", "x": point[0], "y": point[1] },
                { "type": "pointerDown", "button": 0 },
                { "type": "pointerUp", "button": 0 },
            ],
        }]))
        .await
    }

    pub(crate) async fn press(&self, key: &str) -> Result<(), String> {
        let key = keys::of_key(key)?.to_string();
        self.perform(json!([{
            "type": "key",
            "id": "keyboard",
            "actions": [
                { "type": "keyDown", "value": key },
                { "type": "keyUp", "value": key },
            ],
        }]))
        .await
    }

    /// Writes a text through the window around the page, and waits until the
    /// page gets the event. The window has a way of its own to the page, so a
    /// later command could come before the text.
    async fn write(&self, event: &str, text: &str, script: &str) -> Result<(), String> {
        // A world of its own in the page: the page does not see it, and it
        // works also when the scripts of the page are off. The event comes to
        // the window before each handler of the page.
        let world = json!({ "context": self.context, "sandbox": "weave" });
        let wait = format!(
            "globalThis.came = new Promise(done => window.addEventListener(\
             '{event}', () => done(), {{ capture: true, once: true }})); 0"
        );
        self.evaluate_in(world.clone(), &wait).await?;
        let script = format!(
            "(() => {{ const text = {}; {script} }})()",
            Value::from(text)
        );
        self.evaluate(&self.window, &script).await?;
        match tokio::time::timeout(INPUT, self.evaluate_in(world, "globalThis.came")).await {
            Ok(came) => came.map(|_| ()),
            Err(_) => Err(format!("no field took the text {text:?}")),
        }
    }

    /// Inserts the text as one input, as Chromium does. The keys of BiDi would
    /// give one input for each character, and a new line would send a form.
    pub(crate) async fn insert_text(&self, text: &str) -> Result<(), String> {
        if self.end_composition(text).await? {
            return Ok(());
        }
        let script = "windowUtils.sendContentCommandEvent('insertText', null, text);";
        self.write("beforeinput", text, script).await
    }

    /// Ends the open composition with this text. The result is `false` when
    /// there is none.
    async fn end_composition(&self, text: &str) -> Result<bool, String> {
        let composing = self
            .evaluate(&self.window, "!!window.weaveMethod?.hasComposition")
            .await?;
        if composing["value"] != true {
            return Ok(false);
        }
        let script = "weaveMethod.commitCompositionWith(text);";
        self.write("compositionend", text, script).await?;
        Ok(true)
    }

    pub(crate) async fn compose(&self, text: &str) -> Result<(), String> {
        // No text is the end of a composition, as in Chromium.
        if text.is_empty() {
            return self.end_composition(text).await.map(|_| ());
        }
        let script = format!(
            "{METHOD}; \
             if (!weaveMethod.beginInputTransactionForTests(window)) throw new Error('no input'); \
             weaveMethod.setPendingCompositionString(text); \
             weaveMethod.appendClauseToPendingComposition(\
                 text.length, weaveMethod.ATTR_RAW_CLAUSE); \
             weaveMethod.setCaretInPendingComposition(text.length); \
             weaveMethod.flushPendingComposition();"
        );
        self.write("beforeinput", text, &script).await
    }

    pub(crate) async fn disable_javascript(&self) -> Result<(), String> {
        let off = "gBrowser.selectedBrowser.browsingContext.allowJavascript = false";
        self.evaluate(&self.window, off).await?;
        self.scripts_off.store(true, Ordering::Relaxed);
        Ok(())
    }

    pub(crate) fn release_requests(&self) {
        let held = self.record().release();
        for id in held {
            self.socket
                .send("network.continueRequest", json!({ "request": id }));
        }
    }

    pub(crate) fn record(&self) -> MutexGuard<'_, Record> {
        self.socket.record()
    }

    pub(crate) async fn set_files(&self, element: &str, paths: &[PathBuf]) -> Result<bool, String> {
        let found = self.evaluate(&self.context, element).await?;
        let Some(id) = found["sharedId"].as_str() else {
            return Ok(false);
        };
        self.socket
            .call(
                "input.setFiles",
                json!({
                    "context": self.context,
                    "element": { "sharedId": id },
                    "files": paths,
                }),
            )
            .await?;
        Ok(true)
    }
}
