//! `WEAVE_BROWSER` chooses the browser. These tests need no browser.

use std::process::Command;

use weave_browser_test::Page;

/// Set in the child process that opens the page.
const CHILD: &str = "WEAVE_BROWSER_CHOICE_CHILD";

/// Runs `test` of this file in a process of its own, with this browser and
/// with programs that do not exist. The result is what the failure says.
fn open_with(test: &str, browser: Option<&str>) -> String {
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .env(CHILD, "1")
        .env("WEAVE_CHROMIUM", "/no/such/chromium")
        .env("WEAVE_FIREFOX", "/no/such/firefox")
        // No test here can start Safari: no such program, and no `CI`.
        .env("WEAVE_SAFARIDRIVER", "/no/such/safaridriver")
        .env_remove("CI")
        .env_remove("WEAVE_BROWSER")
        .args(["--exact", test, "--nocapture"]);
    if let Some(browser) = browser {
        command.env("WEAVE_BROWSER", browser);
    }
    let result = command.output().unwrap();
    assert!(!result.status.success(), "a browser started: {result:?}");
    String::from_utf8_lossy(&result.stderr).into_owned()
}

#[tokio::test]
async fn an_unknown_browser_is_an_error_that_names_the_known_ones() {
    if std::env::var_os(CHILD).is_some() {
        Page::open().await;
        return;
    }
    let test = "an_unknown_browser_is_an_error_that_names_the_known_ones";
    for browser in ["netscape", "Chromium", ""] {
        let failure = open_with(test, Some(browser));
        let expected = format!(
            "WEAVE_BROWSER is `{browser}`. The known values: `chromium`, `firefox`, `safari`"
        );
        assert!(failure.contains(&expected), "{failure}");
        // It fails before it looks for a program.
        assert!(!failure.contains("WEAVE_CHROMIUM"), "{failure}");
    }
}

#[tokio::test]
async fn chromium_is_the_default() {
    if std::env::var_os(CHILD).is_some() {
        Page::open().await;
        return;
    }
    for browser in [None, Some("chromium")] {
        let failure = open_with("chromium_is_the_default", browser);
        assert!(
            failure.contains("WEAVE_CHROMIUM is `/no/such/chromium`"),
            "{failure}"
        );
    }
}

#[tokio::test]
async fn firefox_is_a_choice_with_a_program_of_its_own() {
    if std::env::var_os(CHILD).is_some() {
        Page::open().await;
        return;
    }
    let test = "firefox_is_a_choice_with_a_program_of_its_own";
    let failure = open_with(test, Some("firefox"));
    assert!(
        failure.contains("WEAVE_FIREFOX is `/no/such/firefox`"),
        "{failure}"
    );
}

/// Safari opens a window, so it starts only in CI, and the check comes before
/// the program is looked for.
#[tokio::test]
async fn safari_without_ci_is_an_error_before_a_program_starts() {
    if std::env::var_os(CHILD).is_some() {
        Page::open_basic().await;
        return;
    }
    let failure = open_with(
        "safari_without_ci_is_an_error_before_a_program_starts",
        Some("safari"),
    );
    assert!(
        failure.contains("the variable `CI` is not set"),
        "{failure}"
    );
    assert!(!failure.contains("WEAVE_SAFARIDRIVER"), "{failure}");
}

#[tokio::test]
async fn safari_has_only_the_pages_of_open_basic() {
    if std::env::var_os(CHILD).is_some() {
        Page::open().await;
        return;
    }
    let failure = open_with("safari_has_only_the_pages_of_open_basic", Some("safari"));
    assert!(
        failure.contains("the browser `safari` has only the pages of `Page::open_basic`"),
        "{failure}"
    );
    assert!(!failure.contains("`CI`"), "{failure}");
}
