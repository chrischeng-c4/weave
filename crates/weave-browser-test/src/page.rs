//! One tab of a headless browser.
//!
//! Every wait is for a condition. A failure says what the page showed.

#[cfg(test)]
mod waits;

use std::time::Duration;

use serde_json::Value;
use tokio::time::Instant;

use crate::driver::Driver;
use crate::record::{PostRule, Request};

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
    driver: Driver,
    /// Whether the page is one of [`Page::open_basic`].
    basic: bool,
    /// How long a wait can take.
    pub timeout: Duration,
}

/// A JavaScript string literal.
fn literal(text: &str) -> String {
    Value::from(text).to_string()
}

impl Page {
    /// Starts a browser with an empty tab. It waits for a place first (ADR
    /// 0034). Open the pages of one test on one thread: a page on another
    /// thread needs a place of its own.
    ///
    /// # Panics
    ///
    /// When `WEAVE_BROWSER` names an unknown browser, or when the browser is
    /// not there or cannot start. Every other method panics when the browser
    /// does not do what the method says, or cannot do it at all.
    pub async fn open() -> Self {
        // Before a program starts: a test must not run half way.
        assert!(
            Driver::chosen() != "safari",
            "the browser `safari` has only the pages of `Page::open_basic` (ADR 0029): \
             `Page::open` needs what classic WebDriver does not have"
        );
        Self::start(false).await
    }

    async fn start(basic: bool) -> Self {
        let page = Self {
            driver: Driver::start().await,
            basic,
            timeout: Duration::from_secs(10),
        };
        page.done(page.driver.prepare().await).await;
        page
    }

    /// Starts a browser as [`Page::open`] does, for a test that runs in any
    /// browser, with the marker `needs any browser` (ADR 0029).
    ///
    /// The page has only what a driver of each browser can do: `goto`,
    /// `reload`, `back`, `eval`, the waits and checks on it, `click`,
    /// `type_into`, `press` and `set_files`. `set_files` panics in Safari. Every other method panics, also in Chromium and
    /// Firefox, so a test cannot start to use what another browser does not
    /// have. [`crate::TestServer::watch`] tells what the page sent.
    ///
    /// The driver of another browser can type a text key by key. So do not
    /// depend on the text of `type_into` coming as one input and without key
    /// events.
    ///
    /// ```no_run
    /// # async fn example(app: axum::Router) {
    /// use weave_browser_test::{Page, TestServer};
    ///
    /// let server = TestServer::watch(app).await;
    /// let page = Page::open_basic().await;
    /// page.goto(&server.url("/form")).await;
    /// page.type_into("#name", "Ada").await;
    /// page.click("button").await;
    /// page.wait_for("the message", "!!document.querySelector('.done')").await;
    /// # }
    /// ```
    ///
    /// # Panics
    ///
    /// As [`Page::open`].
    pub async fn open_basic() -> Self {
        Self::start(true).await
    }

    #[cfg(test)]
    pub(crate) fn with_driver(driver: Driver, basic: bool) -> Self {
        Self {
            driver,
            basic,
            timeout: Duration::from_secs(10),
        }
    }

    /// Ends the test when a basic page is asked for more than every browser
    /// can do.
    fn full(&self, method: &str) {
        assert!(
            !self.basic,
            "the browser `{}` has no `{method}` on a page from `Page::open_basic`",
            self.driver.name()
        );
    }

    /// The result of the driver. A problem is a failure of the test.
    async fn done<T>(&self, result: Result<T, String>) -> T {
        match result {
            Ok(result) => result,
            Err(problem) => panic!("{problem}\n{}", self.describe().await),
        }
    }

    /// Waits until the console and the violations have what the page did. A test
    /// must not go on without it: it would see too little and pass.
    async fn settle(&self) {
        self.done(self.driver.wait_for_events().await).await;
    }

    /// The value of a JavaScript expression.
    pub async fn eval(&self, expression: &str) -> Value {
        match self.driver.eval(expression).await {
            Ok(value) => {
                self.settle().await;
                value
            }
            Err(problem) => panic!("`{expression}`: {problem}\n{}", self.describe().await),
        }
    }

    /// The web manifest of the page as the browser read it: `url`, `errors`
    /// and `data`, the text of the file.
    pub async fn app_manifest(&self) -> Value {
        self.full("app_manifest");
        self.done(self.driver.app_manifest().await).await
    }

    /// Why the browser would not offer to install the page.
    pub async fn installability_errors(&self) -> Value {
        self.full("installability_errors");
        self.done(self.driver.installability_errors().await).await
    }

    /// Stops the scripts of the page that is open, for example its timers, and
    /// of each page that loads after it.
    pub async fn disable_javascript(&self) {
        self.full("disable_javascript");
        self.done(self.driver.disable_javascript().await).await;
    }

    /// Runs a script in each page that loads after this, before the scripts of
    /// the page. The content security policy of the page does not apply to it.
    ///
    /// A `var` and a function of the script are globals of the page. A `let` or
    /// a `const` is one only in Chromium, so set a value on `window` for it.
    pub async fn run_before_load(&self, script: &str) {
        self.full("run_before_load");
        self.done(self.driver.run_before_load(script).await).await;
    }

    /// Sets this tab's viewport in CSS pixels, before or after navigation.
    pub async fn set_viewport(&self, width: u32, height: u32) {
        self.full("set_viewport");
        self.done(self.driver.set_viewport(width, height).await)
            .await;
        self.wait_for(
            "the new viewport",
            &format!("innerWidth === {width} && innerHeight === {height}"),
        )
        .await;
    }

    /// Opens a URL and waits until the page is loaded.
    pub async fn goto(&self, url: &str) {
        self.mark_window().await;
        self.done(self.driver.goto(url).await).await;
        self.wait_for_load().await;
    }

    /// Loads the page again and waits until it is loaded.
    pub async fn reload(&self) {
        self.mark_window().await;
        self.done(self.driver.reload().await).await;
        self.wait_for_load().await;
    }

    /// Goes back one entry of the history, as the button of the browser does.
    /// Wait then for what the page shows.
    ///
    /// Use it in a test that runs in any browser, and not `history.back()` in
    /// [`Page::eval`]: Safari loses a script that it gets while it restores a
    /// page, and then answers no more (ADR 0029).
    pub async fn back(&self) {
        self.done(self.driver.back().await).await;
        self.settle().await;
    }

    /// Waits until a page without the mark is loaded.
    async fn wait_for_load(&self) {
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
    /// request of the kind `Document`. A page of [`Page::open_basic`] asks
    /// [`crate::TestServer::received`] instead.
    pub async fn window_is_marked(&self) -> bool {
        self.eval(&format!("{MARK} === true")).await == true
    }

    /// Clicks the middle of an element with the mouse, when the page is loaded
    /// and drawn. An element can be a frame, also one of another site.
    pub async fn click(&self, selector: &str) {
        self.wait_for("a loaded page", "document.readyState === 'complete'")
            .await;
        // Scroll once. Layout can move again when a density change reflows
        // the page. Poll from the host because requestAnimationFrame callbacks
        // do not run after disable_javascript. Never retry a form submission.
        let selector_js = literal(selector);
        self.eval(&format!(
            "document.querySelector({selector_js})?.scrollIntoView({{block:'center',behavior:'instant'}})"
        )).await;
        self.wait_until_drawn().await;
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
        self.done(self.driver.click(&point).await).await;
        self.settle().await;
    }

    /// A new page has its elements before the browser draws it, and a mouse
    /// event in that time can be lost.
    async fn wait_until_drawn(&self) {
        let end = Instant::now() + self.timeout;
        loop {
            // An error is normal while one page replaces another.
            let last = match self.driver.is_drawn().await {
                Ok(true) => return,
                Ok(false) => String::new(),
                Err(problem) => problem,
            };
            if Instant::now() > end {
                panic!("waited for a drawn page {last}\n{}", self.describe().await);
            }
            tokio::time::sleep(AGAIN).await;
        }
    }

    /// Presses and releases a key, for example `Enter`, `ArrowDown` or `a`. The
    /// events are trusted, as those of a real keyboard.
    pub async fn press(&self, key: &str) {
        self.done(self.driver.press(key).await).await;
        self.settle().await;
    }

    /// Clicks a text field and types in it. The text replaces the old one. It
    /// comes as one input and without key events, as from the clipboard.
    pub async fn type_into(&self, selector: &str, text: &str) {
        self.click(selector).await;
        self.eval(&format!(
            "document.querySelector({}).select()",
            literal(selector)
        ))
        .await;
        self.done(self.driver.insert_text(text).await).await;
        self.settle().await;
    }

    /// Writes the text of an open composition of an input method, for example
    /// of a Chinese one, at the cursor of the focused field.
    pub async fn compose(&self, text: &str) {
        self.full("compose");
        self.done(self.driver.compose(text).await).await;
        self.settle().await;
    }

    /// Inserts text into the focused field, as one input and without key events.
    /// It ends an open composition.
    pub async fn insert_text(&self, text: &str) {
        self.full("insert_text");
        self.done(self.driver.insert_text(text).await).await;
        self.settle().await;
    }

    /// Chooses files in a file input, as the file dialog does. The paths are
    /// absolute. Without a path, the field is empty after it. It works also after
    /// [`Page::disable_javascript`].
    pub async fn set_files(&self, selector: &str, paths: &[std::path::PathBuf]) {
        let element = format!("document.querySelector({})", literal(selector));
        if !self
            .done(self.driver.set_files(&element, paths).await)
            .await
        {
            panic!("no element `{selector}`\n{}", self.describe().await);
        }
        self.settle().await;
    }

    /// Waits until the condition is true. `what` names it in the failure.
    pub async fn wait_for(&self, what: &str, condition: &str) {
        let end = Instant::now() + self.timeout;
        loop {
            // An error is normal while one page replaces another.
            let last = match self.driver.eval(&format!("Boolean({condition})")).await {
                Ok(value) if value == true => {
                    self.done(self.driver.wait_for_condition().await).await;
                    return;
                }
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
        self.full("requests");
        self.driver.record("requests").requests.clone()
    }

    /// The posts of [`Page::requests`].
    pub fn posts(&self) -> Vec<Request> {
        self.full("posts");
        let mut requests = self.requests();
        requests.retain(|request| request.method == "POST");
        requests
    }

    /// Waits until the page sent at least `count` posts. It does not show that
    /// no other post follows.
    pub async fn wait_for_posts(&self, count: usize) {
        self.full("wait_for_posts");
        self.wait_until(&format!("{count} posts"), || self.posts().len() >= count)
            .await;
    }

    /// Waits until the page sent at least `count` requests to a path such as
    /// `/api/tasks`, with any method and query.
    pub async fn wait_for_requests(&self, path: &str, count: usize) {
        self.full("wait_for_requests");
        self.wait_until(&format!("{count} requests to {path}"), || {
            let record = self.driver.record("requests");
            let sent = record.requests.iter().filter(|sent| sent.is_for(path));
            sent.count() >= count
        })
        .await;
    }

    /// The requests of [`Page::requests`] that the page stopped before their
    /// end, for example with an `AbortController`.
    pub fn cancelled(&self) -> Vec<Request> {
        self.full("cancelled");
        self.driver.record("cancelled").cancelled()
    }

    /// Waits until the page stopped at least `count` requests.
    pub async fn wait_for_cancelled(&self, count: usize) {
        self.full("wait_for_cancelled");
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
        self.full("on_post");
        self.driver.record("on_post").rule = rule;
    }

    /// Sets what happens to the requests to a path such as `/api/tasks` from
    /// now on, with each method and any query. It comes before
    /// [`Page::on_post`].
    pub fn on_path(&self, path: &str, rule: PostRule) {
        self.full("on_path");
        self.driver
            .record("on_path")
            .paths
            .insert(path.to_owned(), rule);
    }

    /// The same as [`Page::release_requests`].
    pub fn release_posts(&self) {
        self.full("release_posts");
        self.release_requests();
    }

    /// Sends the held requests to the server. New requests are not held: the
    /// rules of [`Page::on_post`] and [`Page::on_path`] are gone.
    pub fn release_requests(&self) {
        self.full("release_requests");
        self.driver.release_requests();
    }

    /// The console messages, the errors of scripts and the errors of the
    /// browser. They have what the page did before the last method returned. In
    /// Chromium, a promise that fails without a `catch` can come a moment later.
    ///
    /// What a handler does after it started a page load can be lost, because the
    /// next page takes the place of this one. To see it, hold the load of the
    /// next page with [`Page::on_path`].
    ///
    /// What a handler does after an `alert`, or after an `XMLHttpRequest` that
    /// is not `async`, can come later in Firefox.
    pub fn console(&self) -> Vec<String> {
        self.full("console");
        self.driver.record("console").console.clone()
    }

    /// The violations of the content security policy.
    ///
    /// The one of a blocked frame can come a moment later. Wait for it with
    /// [`Page::wait_for_violation`].
    pub fn violations(&self) -> Vec<String> {
        self.full("violations");
        self.driver.record("violations").violations.clone()
    }

    /// Waits until the browser reported a violation.
    pub async fn wait_for_violation(&self) {
        self.full("wait_for_violation");
        self.wait_until("a violation", || !self.violations().is_empty())
            .await;
    }

    /// The HTTP status of the last page that the browser loaded. The answer to
    /// a `fetch` of a script does not change it.
    pub fn status(&self) -> Option<u16> {
        self.full("status");
        self.driver.record("status").document_status
    }

    /// What the page shows and what the browser reported, for a failure.
    pub async fn describe(&self) -> String {
        let html = self
            .driver
            .eval(
                "location.href + '\\n' + document.documentElement.outerHTML.slice(0, 4000) + \
                 '\\nfields: ' + JSON.stringify([...document.querySelectorAll('input')]\
                 .map(e => [e.name, e.value]))",
            )
            .await
            .map_or_else(
                |problem| format!("(the page cannot be read: {problem})"),
                |value| value.as_str().unwrap_or_default().to_owned(),
            );
        format!("the page: {html}\n{}", self.driver.report())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the page says when it does `action` with a driver that has nothing.
    async fn failure_of<F>(basic: bool, action: impl FnOnce(Page) -> F) -> String
    where
        F: Future<Output = ()> + Send + 'static,
    {
        let page = Page {
            driver: Driver::Nothing,
            timeout: Duration::from_millis(50),
            basic,
        };
        let problem = tokio::spawn(action(page))
            .await
            .expect_err("a missing method must not pass");
        *problem
            .into_panic()
            .downcast::<String>()
            .expect("a message")
    }

    async fn failure<F>(action: impl FnOnce(Page) -> F) -> String
    where
        F: Future<Output = ()> + Send + 'static,
    {
        failure_of(false, action).await
    }

    /// A page of [`Page::open_basic`] has only what every browser can do.
    #[tokio::test]
    async fn a_basic_page_has_no_more_than_every_browser_can_do() {
        macro_rules! check {
            ($($method:literal: $page:ident => $action:expr;)*) => {$(
                let message = failure_of(true, |$page| async move { let _ = $action; }).await;
                assert_eq!(
                    message,
                    format!(
                        "the browser `nothing` has no `{}` on a page from `Page::open_basic`",
                        $method
                    )
                );
            )*};
        }
        check! {
            "app_manifest": page => page.app_manifest().await;
            "installability_errors": page => page.installability_errors().await;
            "disable_javascript": page => page.disable_javascript().await;
            "run_before_load": page => page.run_before_load("1").await;
            "set_viewport": page => page.set_viewport(1, 1).await;
            "compose": page => page.compose("a").await;
            "insert_text": page => page.insert_text("a").await;
            "requests": page => page.requests();
            "posts": page => page.posts();
            "wait_for_posts": page => page.wait_for_posts(0).await;
            "wait_for_requests": page => page.wait_for_requests("/", 0).await;
            "cancelled": page => page.cancelled();
            "wait_for_cancelled": page => page.wait_for_cancelled(0).await;
            "on_post": page => page.on_post(PostRule::Hold);
            "on_path": page => page.on_path("/", PostRule::Hold);
            "release_posts": page => page.release_posts();
            "release_requests": page => page.release_requests();
            "console": page => page.console();
            "violations": page => page.violations();
            "wait_for_violation": page => page.wait_for_violation().await;
            "status": page => page.status();
        }
        // These need the browser, and not the check.
        for (method, part) in [
            (
                "back",
                failure_of(true, |page| async move { page.back().await }).await,
            ),
            (
                "eval",
                failure_of(true, |page| async move {
                    page.eval("1").await;
                })
                .await,
            ),
            (
                "press",
                failure_of(true, |page| async move { page.press("a").await }).await,
            ),
            (
                "set_files",
                failure_of(
                    true,
                    |page| async move { page.set_files("input", &[]).await },
                )
                .await,
            ),
        ] {
            assert_eq!(part, format!("the browser `nothing` has no `{method}`"));
        }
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
            "back": page => page.back().await;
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
