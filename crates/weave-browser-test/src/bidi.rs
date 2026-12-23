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

/// Presses and releases each key, one after the other.
fn strokes(keys: &[char]) -> Value {
    let strokes = keys.iter().flat_map(|key| {
        ["keyDown", "keyUp"].map(|kind| json!({ "type": kind, "value": key.to_string() }))
    });
    json!([{ "type": "key", "id": "keyboard", "actions": strokes.collect::<Vec<_>>() }])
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

    /// The result of an expression, as a value of BiDi.
    async fn evaluate(&self, context: &str, expression: &str) -> Result<Value, String> {
        let mut done = self
            .socket
            .call(
                "script.evaluate",
                json!({
                    "expression": expression,
                    "target": { "context": context },
                    "awaitPromise": true,
                }),
            )
            .await?;
        if done["type"] == "exception" {
            return Err(done["exceptionDetails"]["text"]
                .as_str()
                .unwrap_or("an exception")
                .to_owned());
        }
        Ok(done["result"].take())
    }

    pub(crate) async fn eval(&self, expression: &str) -> Result<Value, String> {
        let remote = self.evaluate(&self.context, expression).await?;
        Ok(value::json_of(&remote))
    }

    pub(crate) async fn run_before_load(&self, script: &str) -> Result<(), String> {
        self.socket
            .call(
                "script.addPreloadScript",
                json!({
                    "functionDeclaration": format!("() => {{\n{script}\n}}"),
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
        self.perform(strokes(&[keys::of_key(key)?])).await
    }

    /// Types the text with the keyboard, over the selected text.
    pub(crate) async fn insert_text(&self, text: &str) -> Result<(), String> {
        let mut keys = keys::of_text(text)?;
        if keys.is_empty() {
            // No text still replaces the selection.
            let selected = "(field => !!field && field.selectionStart !== field.selectionEnd)\
                            (document.activeElement)";
            if self.eval(selected).await? != true {
                return Ok(());
            }
            keys.push(keys::of_key("Backspace")?);
        }
        self.perform(strokes(&keys)).await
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
