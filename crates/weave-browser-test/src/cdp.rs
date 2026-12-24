//! The driver of Chromium: the commands of the DevTools protocol (CDP).

mod chromium;
mod devtools;
mod keyboard;

use std::path::PathBuf;
use std::sync::MutexGuard;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde_json::{Value, json};

use crate::process::Process;
use crate::record::Record;
use devtools::DevTools;

/// How long the page can take to answer while the next page is on its way.
const LEAVING: Duration = Duration::from_secs(1);

/// Is done when the page drew. The second callback shows that the frame of the
/// first one is over.
const DRAWN: &str = "new Promise(done => \
     requestAnimationFrame(() => requestAnimationFrame(() => done(true))))";

/// Removes the files of a field, with the events of a choice.
const EMPTY: &str = "function () { \
     if (!this.files.length) return; \
     this.value = ''; \
     this.dispatchEvent(new Event('input', { bubbles: true, composed: true })); \
     this.dispatchEvent(new Event('change', { bubbles: true })); \
 }";

/// One tab of a Chromium of its own. Dropping it stops the browser.
pub(crate) struct Cdp {
    devtools: DevTools,
    session: String,
    /// Whether the scripts of the page are off. Then no callback runs.
    scripts_off: AtomicBool,
    _browser: Process,
}

#[cfg(test)]
impl Cdp {
    /// A driver without a browser. See [`DevTools::scripted`].
    pub(crate) fn scripted(
        script: impl FnMut(&str) -> Vec<(Duration, Value)> + Send + 'static,
    ) -> Self {
        Self {
            devtools: DevTools::scripted(script),
            session: "tab".to_owned(),
            scripts_off: AtomicBool::new(false),
            _browser: Process::nothing(),
        }
    }
}

impl Cdp {
    pub(crate) async fn start() -> Self {
        if let Ok(address) = std::env::var("WEAVE_PROTO_SHARED") {
            let devtools = DevTools::connect(&address).await;
            let call = async |method: &'static str, params: Value| {
                devtools.call(None, method, params).await.unwrap_or_else(|problem| panic!("{problem}"))
            };
            let context = call("Target.createBrowserContext", json!({ "disposeOnDetach": true })).await;
            let target = call("Target.createTarget", json!({ "url": "about:blank", "newWindow": true, "browserContextId": context["browserContextId"] })).await;
            let attached = call("Target.attachToTarget", json!({ "targetId": target["targetId"], "flatten": true })).await;
            devtools.record().main_frame = target["targetId"].as_str().map(str::to_owned);
            return Self {
                session: attached["sessionId"].as_str().expect("a session id").to_owned(),
                devtools,
                scripts_off: AtomicBool::new(false),
                _browser: Process::idle(),
            };
        }
        let (browser, address) = chromium::launch().await;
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
        // The id of a tab is the id of its main frame.
        devtools.record().main_frame = target["targetId"].as_str().map(str::to_owned);
        Self {
            devtools,
            session: attached["sessionId"]
                .as_str()
                .expect("a session id")
                .to_owned(),
            scripts_off: AtomicBool::new(false),
            _browser: browser,
        }
    }

    pub(crate) async fn prepare(&self) -> Result<(), String> {
        for domain in [
            "Page.enable",
            "Runtime.enable",
            "Log.enable",
            "Network.enable",
            "Audits.enable",
            // Every request pauses, and the socket task decides about it.
            "Fetch.enable",
        ] {
            self.command(domain, json!({})).await?;
        }
        self.command("Page.bringToFront", json!({})).await?;
        self.command(
            "Emulation.setFocusEmulationEnabled",
            json!({ "enabled": true }),
        )
        .await?;
        Ok(())
    }

    async fn command(&self, method: &'static str, params: Value) -> Result<Value, String> {
        self.devtools
            .call(Some(&self.session), method, params)
            .await
    }

    pub(crate) async fn eval(&self, expression: &str) -> Result<Value, String> {
        let mut result = self
            .command(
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

    /// Waits until the record has what the page did before. Chromium sends an
    /// exception and a violation at once, but it can answer while a handler
    /// still works. The answer to one question comes after the handler. A
    /// rejection without a `catch` can come after it.
    ///
    /// Chromium gives no answer while the next page is on its way, for example
    /// when the test holds its load. Then this does not wait for it.
    ///
    /// An error is an answer too: the page is gone. An `Err` means that there is
    /// no answer.
    pub(crate) async fn wait_for_events(&self) -> Result<(), String> {
        let question = json!({ "expression": "0" });
        let answer = self
            .devtools
            .answer(Some(&self.session), "Runtime.evaluate", question);
        tokio::pin!(answer);
        loop {
            match tokio::time::timeout(LEAVING, &mut answer).await {
                Ok(answer) => return answer.map(|_| ()),
                Err(_) if self.record().next_page.is_some() => return Ok(()),
                Err(_) => {}
            }
        }
    }

    pub(crate) async fn app_manifest(&self) -> Result<Value, String> {
        self.command("Page.getAppManifest", json!({})).await
    }

    pub(crate) async fn installability_errors(&self) -> Result<Value, String> {
        let mut result = self
            .command("Page.getInstallabilityErrors", json!({}))
            .await?;
        Ok(result["installabilityErrors"].take())
    }

    pub(crate) async fn disable_javascript(&self) -> Result<(), String> {
        self.command(
            "Emulation.setScriptExecutionDisabled",
            json!({ "value": true }),
        )
        .await?;
        self.scripts_off.store(true, Ordering::Relaxed);
        Ok(())
    }

    pub(crate) async fn run_before_load(&self, script: &str) -> Result<(), String> {
        self.command(
            "Page.addScriptToEvaluateOnNewDocument",
            json!({ "source": script }),
        )
        .await?;
        Ok(())
    }

    pub(crate) async fn set_viewport(&self, width: u32, height: u32) -> Result<(), String> {
        self.command(
            "Emulation.setDeviceMetricsOverride",
            json!({ "width": width, "height": height, "deviceScaleFactor": 1, "mobile": false }),
        )
        .await?;
        Ok(())
    }

    pub(crate) async fn goto(&self, url: &str) -> Result<(), String> {
        self.load("Page.navigate", json!({ "url": url })).await
    }

    pub(crate) async fn reload(&self) -> Result<(), String> {
        self.load("Page.reload", json!({})).await
    }

    async fn load(&self, method: &'static str, params: Value) -> Result<(), String> {
        let result = self.command(method, params).await?;
        match result["errorText"].as_str() {
            Some(problem) => Err(format!("{method}: {problem}")),
            None => Ok(()),
        }
    }

    pub(crate) async fn click(&self, point: &Value) -> Result<(), String> {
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
            .await?;
        }
        Ok(())
    }

    pub(crate) async fn press(&self, key: &str) -> Result<(), String> {
        for params in keyboard::cdp_key_events(key) {
            self.command("Input.dispatchKeyEvent", params).await?;
        }
        Ok(())
    }

    pub(crate) async fn compose(&self, text: &str) -> Result<(), String> {
        let end = text.encode_utf16().count();
        self.command(
            "Input.imeSetComposition",
            json!({ "text": text, "selectionStart": end, "selectionEnd": end }),
        )
        .await?;
        Ok(())
    }

    pub(crate) async fn insert_text(&self, text: &str) -> Result<(), String> {
        self.command("Input.insertText", json!({ "text": text }))
            .await?;
        Ok(())
    }

    /// An `Err` says which sign did not come. ADR 0029 has the measurements.
    pub(crate) async fn is_drawn(&self) -> Result<bool, String> {
        if self.scripts_off.load(Ordering::Relaxed) {
            // The browser can answer only with a drawn page. It takes the whole
            // page: with a `clip`, a click after it can miss a frame of another
            // site.
            let picture = json!({ "format": "jpeg", "quality": 1 });
            let picture = self.command("Page.captureScreenshot", picture).await;
            return picture.map(|_| true).map_err(|problem| {
                format!("(a screenshot, because the scripts of the page are off): {problem}")
            });
        }
        let frames = self.wait_for_frames().await;
        frames
            .map(|()| true)
            .map_err(|problem| format!("(two callbacks of requestAnimationFrame): {problem}"))
    }

    /// In a world of its own: the page can replace `requestAnimationFrame`.
    async fn wait_for_frames(&self) -> Result<(), String> {
        let frame = self.record().main_frame.clone();
        let world = self
            .command(
                "Page.createIsolatedWorld",
                json!({ "frameId": frame, "worldName": "weave" }),
            )
            .await?;
        let question = json!({
            "expression": DRAWN,
            "contextId": world["executionContextId"],
            "awaitPromise": true,
        });
        self.command("Runtime.evaluate", question).await?;
        Ok(())
    }

    pub(crate) async fn set_files(&self, element: &str, paths: &[PathBuf]) -> Result<bool, String> {
        let found = self
            .command("Runtime.evaluate", json!({ "expression": element }))
            .await?;
        let Some(object) = found["result"]["objectId"].as_str() else {
            return Ok(false);
        };
        self.command(
            "DOM.setFileInputFiles",
            json!({ "objectId": object, "files": paths }),
        )
        .await?;
        // The command does nothing without a file.
        if paths.is_empty() {
            self.command(
                "Runtime.callFunctionOn",
                json!({ "objectId": object, "functionDeclaration": EMPTY }),
            )
            .await?;
        }
        Ok(true)
    }

    pub(crate) fn release_requests(&self) {
        let held = self.record().release();
        for id in held {
            self.devtools.send(
                Some(&self.session),
                "Fetch.continueRequest",
                json!({ "requestId": id }),
                None,
            );
        }
    }

    pub(crate) fn record(&self) -> MutexGuard<'_, Record> {
        self.devtools.record()
    }
}
