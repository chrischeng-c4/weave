//! The driver of Safari: classic WebDriver, which is HTTP and JSON (ADR 0029).
//!
//! It has only what a page of `Page::open_basic` can do. Classic WebDriver
//! gives no console, no violations and no requests.

mod http;
mod safari;
#[cfg(test)]
mod tests;

use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use serde_json::{Value, json};

/// How long an answer can take.
#[derive(Clone, Copy)]
pub(crate) struct Limits {
    /// A new session starts Safari.
    pub(crate) session: Duration,
    /// Each other command.
    pub(crate) command: Duration,
}

impl Limits {
    const HERE: Self = Self {
        session: Duration::from_secs(60),
        command: Duration::from_secs(20),
    };
}

/// The script limit of the session, in milliseconds. Safari sets it with the
/// `setTimeout` of the page, so it must be long: [`crate::CLOCK`] would
/// otherwise run it, so it leaves this one value to the browser. No app writes
/// it by chance. A script that hangs ends by the limit of the command.
const SCRIPT: u32 = 1_000_000_007;

/// `true` after two callbacks of `requestAnimationFrame`, one after the other:
/// the second one shows that the frame of the first is over. A new page has no
/// value, so the sign starts again there.
const DRAWN: &str = "if (window.__weaveDrawn === undefined) {
    window.__weaveDrawn = false;
    requestAnimationFrame(() => requestAnimationFrame(() => { window.__weaveDrawn = true; }));
}
if (!window.__weaveDrawn) return false;
delete window.__weaveDrawn;
return true;";

/// A session of a driver. Dropping it ends the session. The program of the
/// driver stays for the next one.
pub(crate) struct Classic {
    driver: String,
    /// `/session/<id>`.
    session: String,
    limits: Limits,
    /// The shared driver, for as long as the session lives.
    lease: Option<Mutex<safari::Lease>>,
}

impl Classic {
    /// A session of Safari, on the safaridriver of this program.
    pub(crate) async fn start() -> Self {
        Self::on(safari::lease().await).await
    }

    /// A session on a shared driver.
    #[cfg(test)]
    async fn start_on(
        shared: &std::sync::Arc<safari::Shared>,
        named: Option<std::ffi::OsString>,
        ci: Option<std::ffi::OsString>,
        places: &std::path::Path,
    ) -> Self {
        Self::on(shared.lease(named, ci, places, None).await).await
    }

    async fn on(mut lease: safari::Lease) -> Self {
        let (driver, output) = lease.driver();
        match Self::session(&driver, Limits::HERE, &output).await {
            Ok(mut classic) => {
                lease.started();
                classic.lease = Some(Mutex::new(lease));
                classic
            }
            // Dropping the lease stops the driver.
            Err(problem) => panic!("{problem}"),
        }
    }

    /// The same as [`Classic::at`]. A failure also has what the driver
    /// printed, for example why it closed the connection.
    async fn session(
        driver: &str,
        limits: Limits,
        output: &safari::Output,
    ) -> Result<Self, String> {
        match Self::at(driver, limits).await {
            Ok(classic) => Ok(classic),
            Err(problem) => {
                // Its last lines can still be in the pipe.
                tokio::time::sleep(Duration::from_millis(100)).await;
                let output = output.lock().expect("not poisoned");
                Err(format!("{problem}\nthe output of safaridriver:\n{output}"))
            }
        }
    }

    /// A new session of the driver at this address, for example
    /// `127.0.0.1:4444`.
    pub(crate) async fn at(driver: &str, limits: Limits) -> Result<Self, String> {
        let wanted = json!({ "capabilities": { "alwaysMatch": {
            "browserName": "safari",
            // safaridriver waits for a load before it goes on. Without that,
            // "back" returns while Safari restores the page, and a script then
            // is lost for good (ADR 0029).
            "pageLoadStrategy": "normal",
        } } });
        let answer = http::command(driver, "POST", "/session", &wanted, limits.session).await?;
        let id = answer["sessionId"]
            .as_str()
            .ok_or_else(|| format!("`POST /session` of the driver gave no sessionId: {answer}"))?;
        // From here on, a failure ends the session too.
        let classic = Self {
            driver: driver.to_owned(),
            session: format!("/session/{id}"),
            limits,
            lease: None,
        };
        classic
            .post("/timeouts", &json!({ "script": SCRIPT }))
            .await?;
        Ok(classic)
    }

    /// Safari gives the page the focus of its window itself (measured).
    pub(crate) async fn prepare(&self) -> Result<(), String> {
        Ok(())
    }

    async fn post(&self, command: &str, body: &Value) -> Result<Value, String> {
        let path = format!("{}{command}", self.session);
        let answer = http::command(&self.driver, "POST", &path, body, self.limits.command).await;
        match answer {
            Ok(value) => Ok(value),
            Err(problem) => Err(self.with_the_end(problem).await),
        }
    }

    /// Adds how the driver ended, when that is why a command failed.
    async fn with_the_end(&self, problem: String) -> String {
        let Some(lease) = &self.lease else {
            return problem;
        };
        // The end of the process can come after the end of its connection.
        tokio::time::sleep(Duration::from_millis(100)).await;
        let mut lease = lease.lock().unwrap_or_else(PoisonError::into_inner);
        match lease.ended() {
            Some(end) => format!("{problem}\n{end}"),
            None => problem,
        }
    }

    async fn script(&self, script: &str) -> Result<Value, String> {
        self.post("/execute/sync", &json!({ "script": script, "args": [] }))
            .await
    }

    /// The expression is a part of the script itself: the policy of a page
    /// refuses `eval`, and a refused one is a violation.
    pub(crate) async fn eval(&self, expression: &str) -> Result<Value, String> {
        self.script(&format!("return (\n{expression}\n);")).await
    }

    pub(crate) async fn goto(&self, url: &str) -> Result<(), String> {
        self.post("/url", &json!({ "url": url })).await.map(drop)
    }

    pub(crate) async fn reload(&self) -> Result<(), String> {
        self.post("/refresh", &json!({})).await.map(drop)
    }

    pub(crate) async fn back(&self) -> Result<(), String> {
        self.post("/back", &json!({})).await.map(drop)
    }

    pub(crate) async fn is_drawn(&self) -> Result<bool, String> {
        Ok(self.script(DRAWN).await? == true)
    }

    pub(crate) async fn click(&self, point: &Value) -> Result<(), String> {
        let actions = json!({ "actions": [{
            "type": "pointer", "id": "mouse", "parameters": { "pointerType": "mouse" },
            "actions": [
                { "type": "pointerMove", "duration": 0, "x": point[0], "y": point[1] },
                { "type": "pointerDown", "button": 0 },
                { "type": "pointerUp", "button": 0 },
            ],
        }] });
        self.post("/actions", &actions).await.map(drop)
    }

    /// Presses and releases each key, one after the other.
    async fn keys(&self, keys: impl Iterator<Item = char>) -> Result<(), String> {
        let actions: Vec<Value> = keys
            .flat_map(|key| {
                let value = key.to_string();
                [
                    json!({ "type": "keyDown", "value": value }),
                    json!({ "type": "keyUp", "value": value }),
                ]
            })
            .collect();
        let actions =
            json!({ "actions": [{ "type": "key", "id": "keyboard", "actions": actions }] });
        self.post("/actions", &actions).await.map(drop)
    }

    pub(crate) async fn press(&self, key: &str) -> Result<(), String> {
        let key = crate::keys::of_key(key)?;
        self.keys(std::iter::once(key)).await
    }

    /// WebDriver has no command for one input, so the text comes key by key.
    pub(crate) async fn insert_text(&self, text: &str) -> Result<(), String> {
        if text.contains(['\n', '\r']) {
            return Err("the driver of Safari cannot type a line break".to_owned());
        }
        if text.is_empty() {
            return self.press("Backspace").await;
        }
        let mut keys = Vec::new();
        for character in text.chars() {
            keys.push(crate::keys::of_key(&character.to_string())?);
        }
        self.keys(keys.into_iter()).await
    }
}

impl Drop for Classic {
    fn drop(&mut self) {
        // `drop` cannot wait, also not in a panic. The thread has a runtime of
        // its own for the last command.
        std::thread::scope(|scope| {
            let ended = scope.spawn(|| {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .map_err(|error| error.to_string())?;
                runtime.block_on(http::command(
                    &self.driver,
                    "DELETE",
                    &self.session,
                    &Value::Null,
                    self.limits.command,
                ))
            });
            if let Ok(Err(problem)) = ended.join() {
                eprintln!("the session of the driver did not end: {problem}");
                if let Some(lease) = &mut self.lease {
                    let lease = lease.get_mut().unwrap_or_else(PoisonError::into_inner);
                    lease.stop("a session did not end");
                }
            }
        });
    }
}
