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

/// Whether the page is drawn, for the world of the driver. The second callback
/// shows that the frame of the first one is over. The page keeps the value and
/// not a promise: when the page is left, Firefox gives no answer for a promise.
const DRAWN: &str = "(() => { \
     if (globalThis.drawn) { globalThis.drawn = undefined; return true; } \
     if (globalThis.drawn === undefined) { \
         globalThis.drawn = false; \
         requestAnimationFrame(() => \
             requestAnimationFrame(() => { globalThis.drawn = true; })); \
     } \
     return false; \
 })()";

/// How often the driver asks the page, one question after the other, until the
/// record has what the page did.
///
/// Firefox puts the line of an exception in the queue of the page. The first
/// question can be there before it, while a handler still works. The line of a
/// violation passes the queue twice, and the one of a promise that fails without
/// a `catch` three times. Each answer shows that one more pass is over. ADR 0029
/// has the measurement.
///
/// One promise in the page would not do: when the page is left, Firefox gives no
/// answer for it.
const QUESTIONS: usize = 4;

/// How long a text can take to the field.
const INPUT: Duration = Duration::from_secs(5);

/// The input method of the tests, in the window around the page.
const METHOD: &str = "window.weaveMethod ??= \
     Cc['@mozilla.org/text-input-processor;1'].createInstance(Ci.nsITextInputProcessor)";

/// The page that is there now.
const PAGE: &str = "gBrowser.selectedBrowser.browsingContext.currentWindowGlobal.innerWindowId";

/// Says which requests were stopped, and why.
///
/// BiDi has no event for a paused request that the page stops, and it says that
/// a closed `EventSource` completed. The status of the channel shows both. No
/// event tells that it changed, so a timer looks. A request that the test
/// failed has the same status, but also the reason of BiDi. A page that has no
/// answer yet stops only when another one replaces it, so it has no reason here.
/// A page with an answer can be there while its end still comes. Then it is
/// left as each other request of the page.
///
/// A request after a redirect has a channel of its own. Firefox does not say
/// that this one opens, only that it is on its way.
///
/// `refuse` fails a request as a server that cannot be reached.
///
/// It also says the status of a page that Firefox took from its copy: BiDi has
/// only the 304 of the server.
///
/// Firefox names a reason for each stop. Three of them are only for a script
/// that stops its request. The others are the same for a page that is left and
/// for a script, for example one that gives an image another address. So the
/// script waits a moment and looks if the page went away. A request of a worker
/// has no end in Chromium, also when the worker stops it, so it has none here.
/// It belongs to no window. A `fetch` with `keepalive` is the same in each
/// value, so it has no end here either.
///
/// Firefox also stops a request that is over, for example the stream of an
/// `EventSource` that the server ended, or an image that the server confirmed.
/// It says the end of such a request twice, and only the first one is true.
///
/// A load can also start and keep the page, for example with the answer 204.
/// Firefox has ended the requests of the page by then, and no script did.
const WATCH: &str = "send => { \
    const open = new Map(); \
    const said = new Set(); \
    const waiting = new Set(); \
    const answered = new WeakSet(); \
    const there = new WeakSet(); \
    const over = new WeakSet(); \
    let load = null; \
    const byScript = ['', 'FetchDriver::RunAbortAlgorithm', \
                      'XMLHttpRequestMainThread::CloseRequest']; \
    const page = () => \
        gBrowser.selectedBrowser.browsingContext.currentWindowGlobal?.innerWindowId; \
    const id = channel => String(ChannelWrapper.get(channel).id); \
    const isPage = channel => \
        channel.loadInfo.externalContentPolicyType === Ci.nsIContentPolicy.TYPE_DOCUMENT; \
    const isPageHere = channel => isPage(channel) \
        && ChannelWrapper.get(channel).browserElement === gBrowser.selectedBrowser; \
    const isNextPage = channel => isPageHere(channel) && !answered.has(channel); \
    const isOfWorker = ({ loadInfo }) => !loadInfo.innerWindowID \
        && [Ci.nsIContentPolicy.TYPE_FETCH, Ci.nsIContentPolicy.TYPE_XMLHTTPREQUEST] \
            .includes(loadInfo.externalContentPolicyType); \
    const look = channel => { \
        if (![Cr.NS_BINDING_ABORTED, Cr.NS_ERROR_ABORT].includes(channel.status)) return; \
        const from = open.get(channel) ?? page(); \
        open.delete(channel); \
        const number = id(channel); \
        if (said.has(number)) return; \
        said.add(number); \
        if (channel.loadInfo.requestBlockingReason \
            === Ci.nsILoadInfo.BLOCKING_REASON_WEBDRIVER_BIDI) return; \
        const reason = channel.canceledReason; \
        if (isPage(channel) && !answered.has(channel)) send([number, '']); \
        else if (reason === 'navigation' || isOfWorker(channel)) send([number, 'navigation']); \
        else if (byScript.includes(reason)) send([number, '']); \
        else waiting.add({ number, from, at: Date.now() }); \
    }; \
    const decide = stop => { \
        const began = load && load.from === page() && load.at > stop.at - 200; \
        const left = began || page() !== stop.from || [...open.keys()].some(isNextPage); \
        if (!left && Date.now() < stop.at + 200) return; \
        waiting.delete(stop); \
        send([stop.number, left ? 'navigation' : '']); \
    }; \
    window.weaveWatch = { observe(channel, topic) { \
        channel.QueryInterface(Ci.nsIHttpChannel); \
        const isNew = topic === 'http-on-opening-request' \
            || topic === 'http-on-modify-request'; \
        if (isNew && !open.has(channel)) { \
            open.set(channel, page()); \
            over.delete(channel); \
            if (isPageHere(channel)) load = { from: page(), at: Date.now() }; \
        } \
        else if (topic === 'http-on-stop-request') { \
            if (!over.has(channel)) look(channel); \
            over.add(channel); \
            open.delete(channel); \
        } \
        else if (!isNew && isPage(channel)) { \
            if (![301, 302, 303, 307, 308].includes(channel.responseStatus)) \
                answered.add(channel); \
            if (topic === 'http-on-examine-merged-response') \
                send([id(channel), 'copy', channel.responseStatus]); \
        } \
    }, refuse(number) { \
        for (const channel of open.keys()) \
            if (id(channel) === number) channel.cancel(Cr.NS_ERROR_CONNECTION_REFUSED); \
    } }; \
    for (const topic of ['http-on-opening-request', 'http-on-modify-request', \
                         'http-on-examine-response', \
                         'http-on-examine-cached-response', \
                         'http-on-examine-merged-response', 'http-on-stop-request']) \
        Services.obs.addObserver(window.weaveWatch, topic); \
    const arrive = (from, channel) => { \
        if (!answered.has(channel) || there.has(channel) || page() === from) return; \
        there.add(channel); \
        open.set(channel, page()); \
    }; \
    setInterval(() => { \
        [...open.keys()].forEach(look); \
        open.forEach(arrive); \
        waiting.forEach(decide); \
    }, 10); \
}";

/// The world of `eval` when the scripts of the page are off. A callback runs
/// there, and in the page it does not.
const WORLD: &str = "weave-eval";

/// Gives [`WORLD`] the names that the page has: the values on `window`, and the
/// elements and frames that have an `id` or a `name`. It stands before each expression. A declaration
/// has no value, so it does not change the one of the expression.
///
/// The world sees each object of the page through a wrapper, and `===` compares
/// the wrappers. `XPCNativeWrapper` gives the one that the world itself uses,
/// so an element is the same by each of its names.
const NAMES: &str = "var weaveNames = (() => { \
    const page = window.wrappedJSObject; \
    const own = value => Object(value) === value && typeof value !== 'function' \
        ? XPCNativeWrapper(value) : value; \
    if (!globalThis.weaveReady) { \
        globalThis.weaveReady = true; \
        for (const name of Object.keys(page)) \
            if (!(name in window)) window[name] = own(page[name]); \
        Object.setPrototypeOf(globalThis, new Proxy(Object.getPrototypeOf(globalThis), { \
            has: (world, name) => name in world || name in page, \
            get: (world, name) => name in world ? world[name] : own(page[name]), \
        })); \
    } \
    for (const { id } of document.querySelectorAll('[id]')) \
        if (id && !(id in window)) Object.defineProperty(window, id, \
            { configurable: true, get: () => own(page[id]) }); \
    const named = ['iframe', 'frame', 'embed', 'form', 'img', 'object']; \
    for (const one of document.querySelectorAll(named.map(tag => tag + '[name]').join())) { \
        const name = one.getAttribute('name'); \
        if (name && !(name in window)) Object.defineProperty(window, name, \
            { configurable: true, get: () => own(page[name]) }); \
    } \
})(); ";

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

/// The world of the driver in a page or a frame. The page does not see it, and it
/// works also when the scripts of the page are off.
fn world_of(context: &str) -> Value {
    json!({ "context": context, "sandbox": "weave" })
}

/// Adds the frames below a context, for `browsingContext.getTree`.
fn frames_of(tree: &Value, contexts: &mut Vec<String>) {
    for frame in tree["children"].as_array().into_iter().flatten() {
        contexts.extend(frame["context"].as_str().map(str::to_owned));
        frames_of(frame, contexts);
    }
}

#[cfg(test)]
impl Bidi {
    /// A driver for a server that speaks as Firefox does.
    pub(crate) async fn at(address: &str, limit: Duration) -> Self {
        let socket = Socket::connect(address, limit).await;
        Self {
            socket: socket.expect("the socket of the test"),
            context: "tab".to_owned(),
            window: "window".to_owned(),
            scripts_off: AtomicBool::new(false),
            _browser: Process::nothing(),
        }
    }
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
        self.record().window = Some(self.window.clone());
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

    /// Waits until the record has what the page did before. See [`QUESTIONS`].
    ///
    /// An error is an answer too: the page is gone. An `Err` means that there is
    /// no answer.
    pub(crate) async fn wait_for_events(&self) -> Result<(), String> {
        // A frame of another site has a queue of its own.
        let tree = json!({ "root": self.context });
        let tree = self.socket.answer("browsingContext.getTree", tree).await?;
        let mut contexts = vec![self.context.clone()];
        frames_of(&tree["result"]["contexts"][0], &mut contexts);
        for _ in 0..QUESTIONS {
            for context in &contexts {
                let question = json!({
                    "expression": "0",
                    "target": world_of(context),
                    "awaitPromise": false,
                });
                self.socket.answer("script.evaluate", question).await?;
            }
        }
        Ok(())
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

    async fn perform(&self, context: &str, actions: Value) -> Result<(), String> {
        self.socket
            .call(
                "input.performActions",
                json!({ "context": context, "actions": actions }),
            )
            .await?;
        Ok(())
    }

    pub(crate) async fn is_drawn(&self) -> Result<bool, String> {
        let drawn = self.evaluate_in(world_of(&self.context), DRAWN).await?;
        Ok(drawn["value"] == true)
    }

    /// The frame with the focus, for an input. It is the page itself, or a frame
    /// of another site: that one has a process of its own, and an event for the
    /// page does not reach it.
    async fn focused(&self) -> Result<String, String> {
        let next = "(() => { \
             let at = document.activeElement; \
             while (at?.contentDocument) at = at.contentDocument.activeElement; \
             return at?.contentWindow ?? null; \
         })()";
        let mut context = self.context.clone();
        while let Some(frame) = self
            .evaluate_in(world_of(&context), next)
            .await
            .map(|found| found["value"]["context"].as_str().map(str::to_owned))?
        {
            context = frame;
        }
        Ok(context)
    }

    /// The same for the frame at a point of the page, and the point in it.
    async fn at_point(&self, point: &Value) -> Result<(String, Value), String> {
        let (mut context, mut point) = (self.context.clone(), point.clone());
        loop {
            let next = format!(
                "(() => {{ \
                     let [x, y] = {point}; \
                     let at = document.elementFromPoint(x, y); \
                     while (at?.contentWindow) {{ \
                         const box = at.getBoundingClientRect(); \
                         const style = at.ownerDocument.defaultView.getComputedStyle(at); \
                         x -= box.x + at.clientLeft + parseFloat(style.paddingLeft); \
                         y -= box.y + at.clientTop + parseFloat(style.paddingTop); \
                         if (!at.contentDocument) return [at.contentWindow, x, y]; \
                         at = at.contentDocument.elementFromPoint(x, y); \
                     }} \
                     return null; \
                 }})()"
            );
            let found = self.evaluate_in(world_of(&context), &next).await?;
            let Some(frame) = found["value"][0]["value"]["context"].as_str() else {
                return Ok((context, point));
            };
            context = frame.to_owned();
            point = json!([found["value"][1]["value"], found["value"][2]["value"]]);
        }
    }

    pub(crate) async fn click(&self, point: &Value) -> Result<(), String> {
        self.end_old_composition().await?;
        let (context, point) = self.at_point(point).await?;
        let actions = json!([{
            "type": "pointer",
            "id": "mouse",
            "parameters": { "pointerType": "mouse" },
            "actions": [
                { "type": "pointerMove", "x": point[0], "y": point[1] },
                { "type": "pointerDown", "button": 0 },
                { "type": "pointerUp", "button": 0 },
            ],
        }]);
        self.perform(&context, actions).await
    }

    pub(crate) async fn press(&self, key: &str) -> Result<(), String> {
        let key = keys::of_key(key)?.to_string();
        self.end_old_composition().await?;
        // Firefox drops the key then, and says nothing.
        if self.is_composing().await? {
            return Err("Firefox takes no key while a composition is open".to_owned());
        }
        let actions = json!([{
            "type": "key",
            "id": "keyboard",
            "actions": [
                { "type": "keyDown", "value": key },
                { "type": "keyUp", "value": key },
            ],
        }]);
        self.perform(&self.focused().await?, actions).await
    }

    /// Ends a composition that a page before this one left open. Firefox can
    /// keep it, and the next input would write it into this page. It must not
    /// end while the pages change: then no later composition works.
    async fn end_old_composition(&self) -> Result<(), String> {
        let script = format!(
            "if (window.weaveMethod?.hasComposition && window.weavePage !== {PAGE}) \
                 weaveMethod.cancelComposition(); 0"
        );
        self.evaluate(&self.window, &script).await.map(|_| ())
    }

    /// Writes a text through the window around the page, and waits until the
    /// page gets the event. The window has a way of its own to the page, so a
    /// later command could come before the text.
    async fn write(&self, event: &str, text: &str, script: &str) -> Result<(), String> {
        // The event comes to the window before each handler of the page. The
        // field can be in a frame, which has a window of its own.
        let world = world_of(&self.focused().await?);
        let wait = format!(
            "globalThis.came = new Promise(done => {{ \
                 let at = window; \
                 while (at.document.activeElement?.contentDocument) \
                     at = at.document.activeElement.contentWindow; \
                 at.addEventListener('{event}', () => done(), \
                     {{ capture: true, once: true }}); \
             }}); 0"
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

    async fn is_composing(&self) -> Result<bool, String> {
        let composing = self
            .evaluate(&self.window, "!!window.weaveMethod?.hasComposition")
            .await?;
        Ok(composing["value"] == true)
    }

    /// Ends the open composition with this text. The result is `false` when
    /// there is none.
    async fn end_composition(&self, text: &str) -> Result<bool, String> {
        self.end_old_composition().await?;
        if !self.is_composing().await? {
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
        self.end_old_composition().await?;
        // The same text again changes nothing, so no event would come.
        let open = "window.weaveMethod?.hasComposition ? window.weaveText : null";
        if self.evaluate(&self.window, open).await?["value"] == text {
            return Ok(());
        }
        // When Firefox itself ended the composition of the page before, the
        // first try only cleans that up.
        let script = format!(
            "{METHOD}; \
             window.weaveText = text; \
             window.weavePage = {PAGE}; \
             const compose = () => {{ \
                 if (!weaveMethod.beginInputTransactionForTests(window)) \
                     throw new Error('no input'); \
                 weaveMethod.setPendingCompositionString(text); \
                 weaveMethod.appendClauseToPendingComposition(\
                     text.length, weaveMethod.ATTR_RAW_CLAUSE); \
                 weaveMethod.setCaretInPendingComposition(text.length); \
                 return weaveMethod.flushPendingComposition(); \
             }}; \
             if (!compose()) {{ weaveMethod.cancelComposition(); compose(); }}"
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
