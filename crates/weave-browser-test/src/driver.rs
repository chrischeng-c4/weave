//! The driver of one browser: what [`crate::Page`] asks a browser to do.
//!
//! A driver speaks the protocol of its browser. The waits, the click rules and
//! the failure texts are in `Page`, once for all browsers.

use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::MutexGuard;

use serde_json::Value;

use crate::bidi::Bidi;
use crate::cdp::Cdp;
use crate::classic::Classic;
use crate::record::Record;

/// The variable that chooses the browser.
const VARIABLE: &str = "WEAVE_BROWSER";

/// The browsers that [`VARIABLE`] can name. The first one is the default.
const BROWSERS: [&str; 3] = ["chromium", "firefox", "safari"];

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
    /// Safari, through classic WebDriver.
    Classic(Classic),
    /// A browser that can do nothing.
    #[cfg(test)]
    Nothing,
}

/// Calls the driver, or says which method it does not have. The second form is
/// for a method that Safari does not have, the third one for a method that only
/// Chromium has.
macro_rules! on {
    ($driver:expr, $method:literal, $each:ident => $call:expr) => {
        match $driver {
            Driver::Cdp($each) => $call,
            Driver::Bidi($each) => $call,
            Driver::Classic($each) => $call,
            #[cfg(test)]
            Driver::Nothing => missing("nothing", $method),
        }
    };
    ($driver:expr, $method:literal, full $each:ident => $call:expr) => {
        match $driver {
            Driver::Cdp($each) => $call,
            Driver::Bidi($each) => $call,
            Driver::Classic(_) => missing("safari", $method),
            #[cfg(test)]
            Driver::Nothing => missing("nothing", $method),
        }
    };
    ($driver:expr, $method:literal, only $cdp:ident => $call:expr) => {
        match $driver {
            Driver::Cdp($cdp) => $call,
            Driver::Bidi(_) => missing("firefox", $method),
            Driver::Classic(_) => missing("safari", $method),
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
        match Self::chosen() {
            "firefox" => Self::Bidi(Bidi::start().await),
            "safari" => Self::Classic(Classic::start().await),
            _ => Self::Cdp(Cdp::start().await),
        }
    }

    /// The browser that `WEAVE_BROWSER` names.
    pub(crate) fn chosen() -> &'static str {
        choose(std::env::var_os(VARIABLE)).unwrap_or_else(|problem| panic!("{problem}"))
    }

    /// Turns on the reports of the browser, and gives the tab the focus.
    pub(crate) async fn prepare(&self) -> Result<(), String> {
        on!(self, "prepare", each => each.prepare().await)
    }

    /// The name of the browser, as [`VARIABLE`] writes it.
    pub(crate) fn name(&self) -> &'static str {
        match self {
            Self::Cdp(_) => "chromium",
            Self::Bidi(_) => "firefox",
            Self::Classic(_) => "safari",
            #[cfg(test)]
            Self::Nothing => "nothing",
        }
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
        on!(self, "disable_javascript", full each => each.disable_javascript().await)
    }

    pub(crate) async fn run_before_load(&self, script: &str) -> Result<(), String> {
        on!(self, "run_before_load", full each => each.run_before_load(script).await)
    }

    /// Asks for the size. The page can still have the old one after it.
    pub(crate) async fn set_viewport(&self, width: u32, height: u32) -> Result<(), String> {
        on!(self, "set_viewport", full each => each.set_viewport(width, height).await)
    }

    /// Starts to load a URL. The page can still be loading after it.
    pub(crate) async fn goto(&self, url: &str) -> Result<(), String> {
        on!(self, "goto", each => each.goto(url).await)
    }

    /// Starts to load the page again. The page can still be loading after it.
    pub(crate) async fn reload(&self) -> Result<(), String> {
        on!(self, "reload", each => each.reload().await)
    }

    /// Starts to go back one entry of the history. In Safari the page is the
    /// one of before when it returns.
    pub(crate) async fn back(&self) -> Result<(), String> {
        match self {
            Self::Classic(classic) => classic.back().await,
            #[cfg(test)]
            Self::Nothing => missing("nothing", "back"),
            _ => self.eval("(history.back(), null)").await.map(drop),
        }
    }

    /// Whether the browser drew the page after the first call. Ask again after
    /// `false`. The next call after `true` is a first one again.
    pub(crate) async fn is_drawn(&self) -> Result<bool, String> {
        on!(self, "is_drawn", each => each.is_drawn().await)
    }

    /// Waits until the record has what the page did before, for example the
    /// exception of a handler. An `Err` means that the page gave no answer.
    pub(crate) async fn wait_for_events(&self) -> Result<(), String> {
        let answered = match self {
            Self::Cdp(cdp) => cdp.wait_for_events().await,
            Self::Bidi(bidi) => bidi.wait_for_events().await,
            // It records nothing, so there is nothing to wait for.
            Self::Classic(_) => Ok(()),
            #[cfg(test)]
            Self::Nothing => Ok(()),
        };
        answered.map_err(|problem| {
            format!(
                "{problem}. The page did not finish what it does, so the console and the \
                 violations can be incomplete"
            )
        })
    }

    /// The same after a condition. Chromium needs no question then: a condition
    /// is no promise, so its value comes after what the page did.
    pub(crate) async fn wait_for_condition(&self) -> Result<(), String> {
        match self {
            Self::Bidi(_) => self.wait_for_events().await,
            _ => Ok(()),
        }
    }

    /// Presses and releases the mouse at a point `[x, y]` in CSS pixels.
    pub(crate) async fn click(&self, point: &Value) -> Result<(), String> {
        on!(self, "click", each => each.click(point).await)
    }

    pub(crate) async fn press(&self, key: &str) -> Result<(), String> {
        on!(self, "press", each => each.press(key).await)
    }

    pub(crate) async fn compose(&self, text: &str) -> Result<(), String> {
        on!(self, "compose", full each => each.compose(text).await)
    }

    pub(crate) async fn insert_text(&self, text: &str) -> Result<(), String> {
        on!(self, "insert_text", each => each.insert_text(text).await)
    }

    /// Chooses files in the element that a JavaScript expression gives. The
    /// result is `false` when there is no such element.
    pub(crate) async fn set_files(&self, element: &str, paths: &[PathBuf]) -> Result<bool, String> {
        match self {
            Self::Cdp(cdp) => cdp.set_files(element, paths).await,
            Self::Bidi(bidi) => bidi.set_files(element, paths).await,
            // Measured: Safari has the name and the size, and reads no byte.
            Self::Classic(_) => panic!(
                "the browser `safari` cannot use `set_files`: Safari cannot read a file that \
                 safaridriver chooses, so a form would send an empty one (ADR 0029, decision 23)"
            ),
            #[cfg(test)]
            Self::Nothing => missing("nothing", "set_files"),
        }
    }

    /// Sends the held requests to the server, and removes the rules.
    pub(crate) fn release_requests(&self) {
        on!(self, "release_requests", full each => each.release_requests());
    }

    /// What the browser reported, for the text of a failure.
    pub(crate) fn report(&self) -> String {
        match self {
            Self::Classic(_) => {
                "the driver of Safari sees no console, violations or requests".to_owned()
            }
            _ => self.record("describe").report(),
        }
    }

    /// What the browser reported, and the rules for the requests. `method` is
    /// the method of `Page` that needs it.
    pub(crate) fn record(&self, method: &str) -> MutexGuard<'_, Record> {
        match self {
            Self::Cdp(cdp) => cdp.record(),
            Self::Bidi(bidi) => bidi.record(),
            Self::Classic(_) => missing("safari", method),
            #[cfg(test)]
            Self::Nothing => missing("nothing", method),
        }
    }
}
