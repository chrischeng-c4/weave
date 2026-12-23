//! The driver of Firefox: the commands of WebDriver BiDi.

mod firefox;
mod keys;
mod socket;
mod value;

use std::path::PathBuf;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::time::Instant;

use crate::process::Process;
use socket::Socket;
use value::Remote;

/// How long a command can take.
const LIMIT: Duration = Duration::from_secs(20);

/// Gives the page the focus. A new headless window does not have it, and
/// `browsingContext.activate` does not change that.
const FOCUS: &str = "Services.focus.activeWindow = window; gBrowser.selectedBrowser.focus();";

/// One tab of a Firefox of its own. Dropping it stops the browser.
pub(crate) struct Bidi {
    socket: Socket,
    /// The id of the tab.
    context: String,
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

/// The result of a script, or the text of its exception.
fn result(mut done: Value) -> Result<Value, String> {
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
            Ok((socket, context)) => Self {
                socket,
                context,
                _browser: browser,
            },
            Err(problem) => panic!("{problem}"),
        }
    }

    async fn connect(address: &str) -> Result<(Socket, String), String> {
        let socket = Socket::connect(address, LIMIT).await?;
        socket
            .call("session.new", json!({ "capabilities": {} }))
            .await?;
        let context = first_tab(&socket, "content").await?;
        Ok((socket, context))
    }

    /// Gives the page the focus and waits until it has it.
    pub(crate) async fn prepare(&self) -> Result<(), String> {
        let window = first_tab(&self.socket, "chrome").await?;
        self.evaluate(&window, FOCUS).await?;
        let end = Instant::now() + Duration::from_secs(5);
        while self.eval("document.hasFocus()").await? != true {
            if Instant::now() > end {
                return Err("the page of Firefox did not get the focus".to_owned());
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        Ok(())
    }

    /// The result of an expression, as a value of BiDi. An object has only its
    /// handle.
    async fn evaluate(&self, context: &str, expression: &str) -> Result<Value, String> {
        let done = self
            .socket
            .call(
                "script.evaluate",
                json!({
                    "expression": expression,
                    "target": { "context": context },
                    "awaitPromise": true,
                    "resultOwnership": "root",
                    "serializationOptions": { "maxObjectDepth": 0 },
                }),
            )
            .await?;
        result(done)
    }

    pub(crate) async fn eval(&self, expression: &str) -> Result<Value, String> {
        let handle = match value::read(&self.evaluate(&self.context, expression).await?)? {
            Remote::Value(value) => return Ok(value),
            Remote::Object(handle) => handle,
        };
        let done = self
            .socket
            .call(
                "script.callFunction",
                json!({
                    "functionDeclaration": "value => JSON.stringify(value)",
                    "arguments": [{ "handle": handle }],
                    "target": { "context": self.context },
                    "awaitPromise": false,
                }),
            )
            .await?;
        match result(done)?["value"].as_str() {
            Some(text) => serde_json::from_str(text).map_err(|problem| problem.to_string()),
            None => Err("the value has no JSON".to_owned()),
        }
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

    /// Inserts the text as one input, as Chromium does. The keys of BiDi would
    /// give one input for each character, and a new line would send a form.
    pub(crate) async fn insert_text(&self, text: &str) -> Result<(), String> {
        let insert = format!(
            "document.execCommand('insertText', false, {})",
            Value::from(text)
        );
        if self.eval(&insert).await? == true || text.is_empty() {
            Ok(())
        } else {
            Err(format!("no field took the text {text:?}"))
        }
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
