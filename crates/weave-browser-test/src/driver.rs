//! The driver of one browser: what [`crate::Page`] asks a browser to do.
//!
//! A driver speaks the protocol of its browser. The waits, the click rules and
//! the failure texts are in `Page`, once for all browsers.

use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::MutexGuard;
use std::time::Duration;

use serde_json::Value;

use crate::bidi::Bidi;
use crate::cdp::Cdp;
use crate::record::Record;

/// The variable that chooses the browser.
const VARIABLE: &str = "WEAVE_BROWSER";

/// How long the page can take to be done with an input. Chromium gives no
/// answer while the test holds the load of the next page.
const INPUT: Duration = Duration::from_secs(1);

/// The browsers that [`VARIABLE`] can name. The first one is the default.
const BROWSERS: [&str; 2] = ["chromium", "firefox"];

/// The value of [`VARIABLE`] when it is known, or the default.
fn choose(named: Option<OsString>) -> Result<&'static str, String> {
    let Some(named) = named else {
        return Ok(BROWSERS[0]);
    };
    BROWSERS
        .into_iter()
        .find(|browser| named == *browser)
        .ok_or_else(|| {
            format!(
                "{VARIABLE} is `{}`. The known values: `{}`",
                named.display(),
                BROWSERS.join("`, `")
            )
        })
}

/// Ends the test. A driver without a method must not give an empty answer: the
/// test would pass without a check.
fn missing(browser: &str, method: &str) -> ! {
    panic!("the browser `{browser}` has no `{method}`")
}

pub(crate) enum Driver {
    /// Chromium, through the DevTools protocol.
    Cdp(Cdp),
    /// Firefox, through WebDriver BiDi.
    Bidi(Bidi),
    /// A browser that can do nothing.
    #[cfg(test)]
    Nothing,
}

/// Calls the driver, or says which method it does not have. The second form is
/// for a method that only Chromium has.
macro_rules! on {
    ($driver:expr, $method:literal, $each:ident => $call:expr) => {
        match $driver {
            Driver::Cdp($each) => $call,
            Driver::Bidi($each) => $call,
            #[cfg(test)]
            Driver::Nothing => missing("nothing", $method),
        }
    };
    ($driver:expr, $method:literal, only $cdp:ident => $call:expr) => {
        match $driver {
            Driver::Cdp($cdp) => $call,
            Driver::Bidi(_) => missing("firefox", $method),
            #[cfg(test)]
            Driver::Nothing => missing("nothing", $method),
        }
    };
}

/// An `Err` is the text of the problem, without what the page shows.
impl Driver {
    /// Starts the browser that `WEAVE_BROWSER` names. Call
    /// [`Driver::prepare`] next.
    pub(crate) async fn start() -> Self {
        match choose(std::env::var_os(VARIABLE)) {
            Ok("firefox") => Self::Bidi(Bidi::start().await),
            Ok(_) => Self::Cdp(Cdp::start().await),
            Err(problem) => panic!("{problem}"),
        }
    }

    /// Turns on the reports of the browser, and gives the tab the focus.
    pub(crate) async fn prepare(&self) -> Result<(), String> {
        on!(self, "prepare", each => each.prepare().await)
    }

    /// The value of a JavaScript expression. It waits for a promise.
    pub(crate) async fn eval(&self, expression: &str) -> Result<Value, String> {
        on!(self, "eval", each => each.eval(expression).await)
    }

    pub(crate) async fn app_manifest(&self) -> Result<Value, String> {
        on!(self, "app_manifest", only cdp => cdp.app_manifest().await)
    }

    pub(crate) async fn installability_errors(&self) -> Result<Value, String> {
        on!(self, "installability_errors", only cdp => cdp.installability_errors().await)
    }

    pub(crate) async fn disable_javascript(&self) -> Result<(), String> {
        on!(self, "disable_javascript", each => each.disable_javascript().await)
    }

    pub(crate) async fn run_before_load(&self, script: &str) -> Result<(), String> {
        on!(self, "run_before_load", each => each.run_before_load(script).await)
    }

    /// Asks for the size. The page can still have the old one after it.
    pub(crate) async fn set_viewport(&self, width: u32, height: u32) -> Result<(), String> {
        on!(self, "set_viewport", each => each.set_viewport(width, height).await)
    }

    /// Starts to load a URL. The page can still be loading after it.
    pub(crate) async fn goto(&self, url: &str) -> Result<(), String> {
        on!(self, "goto", each => each.goto(url).await)
    }

    /// Starts to load the page again. The page can still be loading after it.
    pub(crate) async fn reload(&self) -> Result<(), String> {
        on!(self, "reload", each => each.reload().await)
    }

    /// Lets the page draw once, so that a callback of `requestAnimationFrame` is
    /// done. A busy Firefox can need longer for it than the time between two
    /// looks at the layout. With Chromium the looks were always enough.
    pub(crate) async fn wait_for_frame(&self) {
        if let Self::Bidi(bidi) = self {
            bidi.wait_for_frame().await;
        }
    }

    /// The same after a click or a key. Firefox waits for the page itself then.
    async fn wait_for_click(&self) {
        if let Self::Cdp(_) = self {
            self.wait_for_input().await;
        }
    }

    /// Waits for what an input caused, as [`Self::wait_for_events`]. Chromium
    /// can answer an input before the page is done with it.
    pub(crate) async fn wait_for_input(&self) {
        match self {
            Self::Cdp(cdp) => {
                let _ = tokio::time::timeout(INPUT, cdp.eval("0")).await;
            }
            Self::Bidi(bidi) => bidi.wait_for_events().await,
            #[cfg(test)]
            Self::Nothing => {}
        }
    }

    /// Waits for what the page did before the last value, in the console and the
    /// violations. Chromium sends an exception and a violation before the value.
    /// A rejection without a `catch` can come after it.
    pub(crate) async fn wait_for_events(&self) {
        if let Self::Bidi(bidi) = self {
            bidi.wait_for_events().await;
        }
    }

    /// Presses and releases the mouse at a point `[x, y]` in CSS pixels.
    pub(crate) async fn click(&self, point: &Value) -> Result<(), String> {
        on!(self, "click", each => each.click(point).await)?;
        self.wait_for_click().await;
        Ok(())
    }

    pub(crate) async fn press(&self, key: &str) -> Result<(), String> {
        on!(self, "press", each => each.press(key).await)?;
        self.wait_for_click().await;
        Ok(())
    }

    pub(crate) async fn compose(&self, text: &str) -> Result<(), String> {
        on!(self, "compose", each => each.compose(text).await)
    }

    pub(crate) async fn insert_text(&self, text: &str) -> Result<(), String> {
        on!(self, "insert_text", each => each.insert_text(text).await)
    }

    /// Chooses files in the element that a JavaScript expression gives. The
    /// result is `false` when there is no such element.
    pub(crate) async fn set_files(&self, element: &str, paths: &[PathBuf]) -> Result<bool, String> {
        on!(self, "set_files", each => each.set_files(element, paths).await)
    }

    /// Sends the held requests to the server, and removes the rules.
    pub(crate) fn release_requests(&self) {
        on!(self, "release_requests", each => each.release_requests());
    }

    /// What the browser reported, and the rules for the requests. `method` is
    /// the method of `Page` that needs it.
    pub(crate) fn record(
        &self,
        #[cfg_attr(
            not(test),
            expect(unused_variables, reason = "each browser has a record")
        )]
        method: &str,
    ) -> MutexGuard<'_, Record> {
        match self {
            Self::Cdp(cdp) => cdp.record(),
            Self::Bidi(bidi) => bidi.record(),
            #[cfg(test)]
            Self::Nothing => missing("nothing", method),
        }
    }
}
