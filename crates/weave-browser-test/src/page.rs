//! One tab of a headless Chromium.
//!
//! Every wait is for a condition. A failure says what the page showed.

use std::time::Duration;

use serde_json::{Value, json};
use tokio::time::Instant;

use crate::chromium::Chromium;
use crate::devtools::{DevTools, PostRule, Request};

/// The name of the value that shows whether the page was loaded again.
const MARK: &str = "window.__weaveMark";

/// How often a wait looks again.
const AGAIN: Duration = Duration::from_millis(10);

/// A tab in a browser of its own. Dropping it stops the browser.
///
/// Selectors are CSS selectors. Conditions are JavaScript expressions. They
/// work also after [`Page::disable_javascript`], which stops only the scripts
/// of the page.
pub struct Page {
    devtools: DevTools,
    session: String,
    /// How long a wait can take.
    pub timeout: Duration,
    _browser: Chromium,
}

/// A JavaScript string literal.
fn literal(text: &str) -> String {
    Value::from(text).to_string()
}

impl Page {
    /// Starts a browser with an empty tab.
    ///
    /// # Panics
    ///
    /// When there is no Chromium, or it cannot start. Every other method
    /// panics when the browser does not do what the method says.
    pub async fn open() -> Self {
        let (browser, address) = Chromium::launch().await;
        let devtools = DevTools::connect(&address).await;
        // The tab that the browser starts with. A second tab can count as
        // hidden, and Chromium then draws it only one time each second.
        let targets = devtools
            .call(None, "Target.getTargets", json!({}))
            .await
            .unwrap_or_else(|problem| panic!("{problem}"));
        let target = targets["targetInfos"]
            .as_array()
            .and_then(|targets| targets.iter().find(|target| target["type"] == "page"))
            .expect("the first tab of the browser");
        let attached = devtools
            .call(
                None,
                "Target.attachToTarget",
                json!({ "targetId": target["targetId"], "flatten": true }),
            )
            .await
            .unwrap_or_else(|problem| panic!("{problem}"));
        let page = Self {
            devtools,
            session: attached["sessionId"]
                .as_str()
                .expect("a session id")
                .to_owned(),
            timeout: Duration::from_secs(10),
            _browser: browser,
        };
        for domain in [
            "Page.enable",
            "Runtime.enable",
            "Log.enable",
            "Network.enable",
            "Audits.enable",
            // Every request pauses, and the socket task decides about it.
            "Fetch.enable",
        ] {
            page.command(domain, json!({})).await;
        }
        page.command("Page.bringToFront", json!({})).await;
        page.command(
            "Emulation.setFocusEmulationEnabled",
            json!({ "enabled": true }),
        )
        .await;
        page
    }

    async fn command(&self, method: &'static str, params: Value) -> Value {
        match self
            .devtools
            .call(Some(&self.session), method, params)
            .await
        {
            Ok(result) => result,
            Err(problem) => panic!("{problem}\n{}", self.describe().await),
        }
    }

    async fn try_eval(&self, expression: &str) -> Result<Value, String> {
        let mut result = self
            .devtools
            .call(
                Some(&self.session),
                "Runtime.evaluate",
                json!({ "expression": expression, "returnByValue": true, "awaitPromise": true }),
            )
            .await?;
        match result.get("exceptionDetails") {
            Some(details) => Err(details["exception"]["description"]
                .as_str()
                .unwrap_or("an exception")
                .to_owned()),
            None => Ok(result["result"]["value"].take()),
        }
    }

    /// The value of a JavaScript expression.
    pub async fn eval(&self, expression: &str) -> Value {
        match self.try_eval(expression).await {
            Ok(value) => value,
            Err(problem) => panic!("`{expression}`: {problem}\n{}", self.describe().await),
        }
    }

    /// The web manifest of the page as the browser read it: `url`, `errors`
    /// and `data`, the text of the file.
    pub async fn app_manifest(&self) -> Value {
        self.command("Page.getAppManifest", json!({})).await
    }

    /// Why the browser would not offer to install the page.
    pub async fn installability_errors(&self) -> Value {
        self.command("Page.getInstallabilityErrors", json!({}))
            .await["installabilityErrors"]
            .take()
    }

    /// Stops the scripts of the page, for the pages that load after this.
    pub async fn disable_javascript(&self) {
        self.command(
            "Emulation.setScriptExecutionDisabled",
            json!({ "value": true }),
        )
        .await;
    }

    /// Runs a script in each page that loads after this, before the scripts of
    /// the page. The content security policy of the page does not apply to it.
    pub async fn run_before_load(&self, script: &str) {
        self.command(
            "Page.addScriptToEvaluateOnNewDocument",
            json!({ "source": script }),
        )
        .await;
    }

    /// Sets this tab's viewport in CSS pixels, before or after navigation.
    pub async fn set_viewport(&self, width: u32, height: u32) {
        self.command(
            "Emulation.setDeviceMetricsOverride",
            json!({ "width": width, "height": height, "deviceScaleFactor": 1, "mobile": false }),
        )
        .await;
        self.wait_for(
            "the new viewport",
            &format!("innerWidth === {width} && innerHeight === {height}"),
        )
        .await;
    }

    /// Opens a URL and waits until the page is loaded.
    pub async fn goto(&self, url: &str) {
        self.load("Page.navigate", json!({ "url": url })).await;
    }

    /// Loads the page again and waits until it is loaded.
    pub async fn reload(&self) {
        self.load("Page.reload", json!({})).await;
    }

    async fn load(&self, method: &'static str, params: Value) {
        self.mark_window().await;
        let result = self.command(method, params).await;
        if let Some(problem) = result["errorText"].as_str() {
            panic!("{method}: {problem}\n{}", self.describe().await);
        }
        self.wait_for(
            "the new page to load",
            &format!("!{MARK} && document.readyState === 'complete'"),
        )
        .await;
    }

    /// Sets a value on `window`. A full page load removes it.
    pub async fn mark_window(&self) {
        self.eval(&format!("{MARK} = true")).await;
    }

    /// Whether the value of [`Page::mark_window`] is still there, which means
    /// that there was no full page load. Wait for the result of an action
    /// before you ask.
    ///
    /// The value stays while a new page is on its way. To rule out a load
    /// that has started, check also that [`Page::requests`] has no new
    /// request of the kind `Document`.
    pub async fn window_is_marked(&self) -> bool {
        self.eval(&format!("{MARK} === true")).await == true
    }

    /// Clicks the middle of an element with the mouse, when the page is loaded
    /// and drawn.
    pub async fn click(&self, selector: &str) {
        // A new page has its elements before the browser draws it, and a
        // mouse event in that time can be lost.
        self.wait_for(
            "a drawn page",
            "document.readyState === 'complete' && performance.getEntriesByType('paint').length > 0",
        )
        .await;
        // Scroll once. Layout can move again when a density change reflows
        // the page. Poll from the host because requestAnimationFrame callbacks
        // do not run after disable_javascript. Never retry a form submission.
        let selector_js = literal(selector);
        self.eval(&format!(
            "document.querySelector({selector_js})?.scrollIntoView({{block:'center',behavior:'instant'}})"
        )).await;
        let centre = format!(
            r#"(() => {{
                const e = document.querySelector({selector_js});
                if (!e) return null;
                const r = e.getBoundingClientRect();
                if (!r.width || !r.height) return null;
                return [r.x + r.width / 2, r.y + r.height / 2];
            }})()"#
        );
        let end = Instant::now() + self.timeout;
        let mut point = self.eval(&centre).await;
        loop {
            if point.is_null() || Instant::now() >= end {
                panic!(
                    "no stable target for `{selector}`\n{}",
                    self.describe().await
                );
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
            let next = self.eval(&centre).await;
            if next == point {
                break;
            }
            point = next;
        }
        for kind in ["mousePressed", "mouseReleased"] {
            self.command(
                "Input.dispatchMouseEvent",
                json!({
                    "type": kind,
                    "x": point[0],
                    "y": point[1],
                    "button": "left",
                    "clickCount": 1,
                }),
            )
            .await;
        }
    }

    /// Dispatches a trusted keyboard press (`keyDown`/`rawKeyDown` + `keyUp`)
    /// through Chrome DevTools Protocol `Input.dispatchKeyEvent`.
    pub async fn press(&self, key: &str) {
        for params in crate::keyboard::cdp_key_events(key) {
            self.command("Input.dispatchKeyEvent", params).await;
        }
    }

    /// Clicks a text field and types in it. The text replaces the old one.
    pub async fn type_into(&self, selector: &str, text: &str) {
        self.click(selector).await;
        self.eval(&format!(
            "document.querySelector({}).select()",
            literal(selector)
        ))
        .await;
        self.command("Input.insertText", json!({ "text": text }))
            .await;
    }

    /// Writes the text of an open composition of an input method, for example
    /// of a Chinese one, at the cursor of the focused field.
    pub async fn compose(&self, text: &str) {
        let end = text.encode_utf16().count();
        self.command(
            "Input.imeSetComposition",
            json!({ "text": text, "selectionStart": end, "selectionEnd": end }),
        )
        .await;
    }

    /// Inserts text into the focused field. It ends an open composition.
    pub async fn insert_text(&self, text: &str) {
        self.command("Input.insertText", json!({ "text": text }))
            .await;
    }

    /// Chooses files in a file input, as the file dialog does. The paths are
    /// absolute. It works also after [`Page::disable_javascript`].
    pub async fn set_files(&self, selector: &str, paths: &[std::path::PathBuf]) {
        let found = self
            .command(
                "Runtime.evaluate",
                json!({ "expression": format!("document.querySelector({})", literal(selector)) }),
            )
            .await;
        let Some(object) = found["result"]["objectId"].as_str() else {
            panic!("no element `{selector}`\n{}", self.describe().await);
        };
        self.command(
            "DOM.setFileInputFiles",
            json!({ "objectId": object, "files": paths }),
        )
        .await;
    }

    /// Waits until the condition is true. `what` names it in the failure.
    pub async fn wait_for(&self, what: &str, condition: &str) {
        let end = Instant::now() + self.timeout;
        loop {
            // An error is normal while one page replaces another.
            let last = match self.try_eval(&format!("Boolean({condition})")).await {
                Ok(value) if value == true => return,
                Ok(_) => String::new(),
                Err(problem) => problem,
            };
            if Instant::now() > end {
                panic!(
                    "waited for {what}: `{condition}` {last}\n{}",
                    self.describe().await
                );
            }
            tokio::time::sleep(AGAIN).await;
        }
    }

    /// The condition must be true now.
    pub async fn expect(&self, what: &str, condition: &str) {
        let holds = self.eval(&format!("Boolean({condition})")).await == true;
        if !holds {
            panic!("expected {what}: `{condition}`\n{}", self.describe().await);
        }
    }

    /// Like `assert!`, for a value that the test has in Rust.
    pub async fn ensure(&self, holds: bool, what: &str) {
        if !holds {
            panic!("expected {what}\n{}", self.describe().await);
        }
    }

    /// Every request that the page sent, in order. It includes the requests
    /// that were held or failed.
    pub fn requests(&self) -> Vec<Request> {
        self.devtools.record().requests.clone()
    }

    /// The posts of [`Page::requests`].
    pub fn posts(&self) -> Vec<Request> {
        let mut requests = self.requests();
        requests.retain(|request| request.method == "POST");
        requests
    }

    /// Waits until the page sent at least `count` posts. It does not show that
    /// no other post follows.
    pub async fn wait_for_posts(&self, count: usize) {
        self.wait_until(&format!("{count} posts"), || self.posts().len() >= count)
            .await;
    }

    /// Waits until the page sent at least `count` requests to a path such as
    /// `/api/tasks`, with any method and query.
    pub async fn wait_for_requests(&self, path: &str, count: usize) {
        self.wait_until(&format!("{count} requests to {path}"), || {
            let record = self.devtools.record();
            let sent = record.requests.iter().filter(|sent| sent.is_for(path));
            sent.count() >= count
        })
        .await;
    }

    /// The requests of [`Page::requests`] that the page stopped before their
    /// end, for example with an `AbortController`.
    pub fn cancelled(&self) -> Vec<Request> {
        self.devtools.record().cancelled()
    }

    /// Waits until the page stopped at least `count` requests.
    pub async fn wait_for_cancelled(&self, count: usize) {
        self.wait_until(&format!("{count} cancelled requests"), || {
            self.cancelled().len() >= count
        })
        .await;
    }

    async fn wait_until(&self, what: &str, holds: impl Fn() -> bool) {
        let end = Instant::now() + self.timeout;
        while !holds() {
            if Instant::now() > end {
                panic!("waited for {what}\n{}", self.describe().await);
            }
            tokio::time::sleep(AGAIN).await;
        }
    }

    /// Sets what happens to the posts from now on.
    pub fn on_post(&self, rule: PostRule) {
        self.devtools.record().rule = rule;
    }

    /// Sets what happens to the requests to a path such as `/api/tasks` from
    /// now on, with each method and any query. It comes before
    /// [`Page::on_post`].
    pub fn on_path(&self, path: &str, rule: PostRule) {
        self.devtools.record().paths.insert(path.to_owned(), rule);
    }

    /// The same as [`Page::release_requests`].
    pub fn release_posts(&self) {
        self.release_requests();
    }

    /// Sends the held requests to the server. New requests are not held: the
    /// rules of [`Page::on_post`] and [`Page::on_path`] are gone.
    pub fn release_requests(&self) {
        let held = {
            let mut record = self.devtools.record();
            record.rule = PostRule::Send;
            record.paths.clear();
            std::mem::take(&mut record.held)
        };
        for id in held {
            self.devtools.send(
                Some(&self.session),
                "Fetch.continueRequest",
                json!({ "requestId": id }),
                None,
            );
        }
    }

    /// The console messages, the errors of scripts and the errors of the
    /// browser.
    pub fn console(&self) -> Vec<String> {
        self.devtools.record().console.clone()
    }

    /// The violations of the content security policy.
    pub fn violations(&self) -> Vec<String> {
        self.devtools.record().violations.clone()
    }

    /// Waits until the browser reported a violation.
    pub async fn wait_for_violation(&self) {
        self.wait_until("a violation", || !self.violations().is_empty())
            .await;
    }

    /// The HTTP status of the last page that the browser loaded. The answer to
    /// a `fetch` of a script does not change it.
    pub fn status(&self) -> Option<u16> {
        self.devtools.record().document_status
    }

    /// What the page shows and what the browser reported, for a failure.
    pub async fn describe(&self) -> String {
        let html = self
            .try_eval(
                "location.href + '\\n' + document.documentElement.outerHTML.slice(0, 4000) + \
                 '\\nfields: ' + JSON.stringify([...document.querySelectorAll('input')]\
                 .map(e => [e.name, e.value]))",
            )
            .await
            .map_or_else(
                |problem| format!("(the page cannot be read: {problem})"),
                |value| value.as_str().unwrap_or_default().to_owned(),
            );
        let record = self.devtools.record();
        let requests = record.request_lines();
        format!(
            "the page: {html}\nstatus: {:?}\nrequests: {requests:?}\nconsole: {:?}\n\
             violations: {:?}",
            record.document_status, record.console, record.violations
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the page says when it does `action` with a driver that has nothing.
    async fn failure<F>(action: impl FnOnce(Page) -> F) -> String
    where
        F: Future<Output = ()> + Send + 'static,
    {
        let page = Page {
            driver: Driver::Nothing,
            timeout: Duration::from_millis(50),
        };
        let problem = tokio::spawn(action(page))
            .await
            .expect_err("a missing method must not pass");
        *problem
            .into_panic()
            .downcast::<String>()
            .expect("a message")
    }

    /// Each method that needs the browser fails with the names of the browser
    /// and the method. An empty answer would let a test pass without a check.
    #[tokio::test]
    async fn a_method_that_the_driver_does_not_have_panics() {
        macro_rules! check {
            ($($method:literal: $page:ident => $action:expr;)*) => {$(
                let message = failure(|$page| async move { let _ = $action; }).await;
                assert_eq!(message, format!("the browser `nothing` has no `{}`", $method));
            )*};
        }
        check! {
            "eval": page => page.eval("1").await;
            "eval": page => page.wait_for("one", "1").await;
            "eval": page => page.describe().await;
            "app_manifest": page => page.app_manifest().await;
            "installability_errors": page => page.installability_errors().await;
            "disable_javascript": page => page.disable_javascript().await;
            "run_before_load": page => page.run_before_load("1").await;
            "set_viewport": page => page.set_viewport(1, 1).await;
            "press": page => page.press("Enter").await;
            "compose": page => page.compose("a").await;
            "insert_text": page => page.insert_text("a").await;
            "set_files": page => page.set_files("input", &[]).await;
            "requests": page => page.requests();
            "requests": page => page.posts();
            "requests": page => page.wait_for_posts(0).await;
            "requests": page => page.wait_for_requests("/", 0).await;
            "cancelled": page => page.cancelled();
            "cancelled": page => page.wait_for_cancelled(0).await;
            "on_post": page => page.on_post(PostRule::Hold);
            "on_path": page => page.on_path("/", PostRule::Hold);
            "release_requests": page => page.release_requests();
            "release_requests": page => page.release_posts();
            "console": page => page.console();
            "violations": page => page.violations();
            "violations": page => page.wait_for_violation().await;
            "status": page => page.status();
        }
    }

    #[tokio::test]
    async fn the_parts_of_a_load_and_a_click_are_named_too() {
        let driver = Driver::Nothing;
        let failure = |part: tokio::task::JoinError| {
            *part.into_panic().downcast::<String>().expect("a message")
        };
        let goto = tokio::spawn(async move { driver.goto("http://a/").await });
        assert_eq!(
            failure(goto.await.unwrap_err()),
            "the browser `nothing` has no `goto`"
        );
        let driver = Driver::Nothing;
        let reload = tokio::spawn(async move { driver.reload().await });
        assert_eq!(
            failure(reload.await.unwrap_err()),
            "the browser `nothing` has no `reload`"
        );
        let driver = Driver::Nothing;
        let click = tokio::spawn(async move { driver.click(&Value::Null).await });
        assert_eq!(
            failure(click.await.unwrap_err()),
            "the browser `nothing` has no `click`"
        );
    }
}
