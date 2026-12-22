# ADR 0029: browser tests in Firefox and Safari, and the check on phones

Status: proposed (2026-12-22, [issue 174](https://github.com/chrischeng-c4/weave/issues/174), epic [168](https://github.com/chrischeng-c4/weave/issues/168)). Nothing of it is built. The [questions](#questions-for-the-maintainer) wait for the maintainer.

## Context

Weave has 222 browser tests. All of them run in headless Chromium, through our own client of the DevTools protocol (CDP) in `crates/weave-browser-test` ([ADR 0009](0009-browser-tests.md)). The notes of v0.11.0 to v0.15.0 in [operations](../operations/README.md) say that Firefox, Safari and phones were not tested. Version 1.0 asks for a record of a check in Chromium, Firefox and Safari ([roadmap](../roadmap.md)).

The tests use one type, `Page`. The client below it does more than move and click. About 125 of the 222 tests need only navigation, JavaScript expressions, clicks, typing, the console and the violations of the policy. The others need one or more of these (counted by a script that reads the test code, so the numbers are close, not exact):

| Need | Tests | CDP today |
|---|---|---|
| The list of requests, or which ones the page cancelled | 49 | `Network`, `Fetch` |
| The HTTP status of the page | 26 | `Network` |
| Hold, fail or answer a request | 19 | `Fetch` |
| Choose files | 14 | `DOM.setFileInputFiles` |
| JavaScript off | 7 | `Emulation` |
| A script before the page loads, for example the test clock | 7 | `Page` |
| Trusted key presses | 4 | `Input` |
| A viewport size | 2 | `Emulation` |
| An open composition of an input method | 1 | `Input.imeSetComposition` |
| The manifest as the browser read it | 1 | `Page.getAppManifest`, `Page.getInstallabilityErrors` |

149 tests also check that there is no violation of the policy, and many of them that the console is empty. So a driver that cannot see these two makes most tests weaker.

## What was measured

On 2026-12-22, on macOS, with a throwaway script and Firefox 162.0.2, headless, with a new profile. The script is not in the repository. No Safari and no WebKit was started.

| Question | Result in Firefox |
|---|---|
| Start until the BiDi socket is ready | 0.6 to 1.2 s |
| Connect with a plain WebSocket, without `geckodriver` | Works: `--remote-debugging-port 0`. The address is on standard error, as with Chromium. |
| Trusted click, choose a file, viewport, script before the page under a strict policy | Works |
| Hold, fail and answer a request; read the body of a post | Works (`network.addIntercept`, `network.addDataCollector`) |
| A request that the page aborts | `network.fetchError` with `NS_BINDING_ABORTED`. A request that the test fails has `NS_ERROR_ABORT`. |
| Violations of the policy | They are entries of `log.entryAdded` with a text. There is no structured event. Also with JavaScript off. |
| JavaScript off | `emulation.setScriptingEnabled` does not exist in Firefox 162. `browsingContext.allowJavascript = false` from the privileged scope works, and the test can still read the page. The profile setting `javascript.enabled` works too. |
| A composition of an input method | BiDi has no command. `nsITextInputProcessor` from the privileged scope works: the page gets trusted `compositionstart`, `compositionupdate` and `compositionend`, and the field has the text. |
| The page has the focus | Only after the privileged scope gives it to the page. Without that, `document.hasFocus()` is `false`, and the composition reaches nothing. |
| `Secure` cookie `__Host-` on plain HTTP | Kept on `127.0.0.1` and `localhost`. A `__Host-` cookie without `Secure` was refused. The same as Chromium. |
| Back to a page without an open stream | Kept in the back/forward cache (bfcache): `pagehide` and `pageshow` have `persisted: true`. It works also with an intercept. |
| Back to a page with an open `EventSource` | **Not kept.** The page loads again, also when it would close the stream in `pagehide`. |

"The privileged scope" is `browsingContext.getTree` with `moz:scope: "chrome"`. It needs the environment variable `MOZ_REMOTE_ALLOW_SYSTEM_ACCESS=1` and is a feature of Firefox only.

`examples/guide` was opened too. The page `/progress` hydrated, the click worked, and the stream ended. After "back", the page with a closed stream was the kept one. The page with an open stream loaded again and its stream started again. There was no error in the console.

So the restore path of `event_source` (`pagehide` closes, `pageshow` opens) does not run in Firefox 162 while a stream is open. The page loads again there, and that must work too.

## Options

### Firefox

| Option | Cost | Can test | Cannot test |
|---|---|---|---|
| **WebDriver BiDi, own client (proposed)** | One more protocol in our crate, on the `tokio-tungstenite` that is there. No new dependency and no driver program. Firefox is on the runner image `ubuntu-24.04`. | Every row of the table above, except the manifest | Installation: desktop Firefox has no such check. A real input method. |
| `geckodriver` with classic WebDriver | A driver program for each machine | Move, click, type, files | Hold or fail a request, the console, violations, scripts before the page |
| `fantoccini` or `thirtyfour` | The same, and more crates | The same | The same |
| Playwright | Node, and its own patched Firefox | Most rows | It is not the Firefox that people use |

### Safari and WebKit

| Option | Cost | Can test | Cannot test |
|---|---|---|---|
| **`safaridriver` on a macOS runner (proposed)** | A small client of classic WebDriver (HTTP and JSON). A macOS job. | The real Safari (27.2 on the images `macos-15` and `macos-26`): its cookies, its bfcache, its forms | No headless mode, so it runs only in CI. One session at a time. Classic WebDriver has no command for intercepts, the console, JavaScript off, a script before the page, or a composition. |
| The WebKit build of Playwright, without Node | A download of about 115 MB for Linux, fixed by version and hash. Our client must speak the patched inspector protocol over a pipe. It has no stability promise. | Headless on Linux and macOS. The protocol has intercepts, JavaScript off, scripts before the page and files. | It is not Safari. Playwright itself says that features depend on the platform. The network code on Linux is not the one of Apple, so a result about cookies says nothing about Safari. No composition command was found. |
| The same build with the Playwright library | Node or Python in the browser tests, and a second set of tests | The same | The same |
| WebKitGTK with `WebKitWebDriver` | An `apt` package (2.52.6 on Ubuntu 24.04) and a virtual display: it has no headless mode | Classic WebDriver on Linux | It is not Safari. The same gaps as `safaridriver`. |
| BiDi in WebKit | — | — | The source of WebKit has it only as an experimental feature that is off in release builds, and its `network` part has no intercept. The documentation of `safaridriver` does not name BiDi. |

The facts about Safari and WebKit come from documents and source code, not from a run. See [Sources](#sources).

### One interface for several drivers

| Option | For | Against |
|---|---|---|
| **`Page` stays, an enum of drivers below it (proposed)** | The tests do not change. Each driver is a module with its own mock test. | `Page` must say what a driver cannot do. |
| A trait with a type parameter on `Page` | Checked by the compiler | Every test and helper gets a type parameter |
| A second crate for each browser | No change of the present crate | Two copies of the waits and the failure texts |
| Use BiDi for Chromium too | One protocol | Chromium needs `chromedriver` or a JavaScript mapper for BiDi. The manifest and the composition stay CDP. It changes 222 tests that work. |

## Decisions

### The client

1. **`Page` stays the only type of the tests.** Below it is an enum with `Cdp`, `Bidi` and later `Classic`. Waits, `describe` and the click rules stay in `Page`.
2. **Rust, no new tool.** Firefox needs only the WebSocket client that is there. Safari needs a few HTTP calls. Neither one is a reason for Node or Python.
3. **`WEAVE_BROWSER` chooses the browser:** `chromium` (the default), `firefox` or `safari`. `WEAVE_FIREFOX` names the program, as `WEAVE_CHROMIUM` does. An unknown value is a panic.
4. **`safari` starts only when the variable `CI` is set.** It opens a window, and a developer machine must not get one from a test run.
5. **A method that the driver does not have panics** and names the browser and the method. It never returns an empty list: a test would pass without a check.
6. **Firefox starts with the privileged scope on.** It is a throwaway profile that loads only the server under test. Only three things use it: the focus, JavaScript off, and the composition. When BiDi gets a command for one of them, use the command.
7. The text of a violation differs between browsers. `violations()` of Firefox gives the same form as today, `<directive> blocked <what>`, made from the log text. A test with a fixed text guards this form. When a policy entry cannot be read, it is reported in full and not dropped.

### Which tests run where

8. **The marker says which browsers a test needs.** `#[ignore = "needs a browser"]` runs in Chromium and Firefox. `#[ignore = "needs Chromium"]` stays for a test that only Chromium can run, with the reason in a comment. `#[ignore = "needs any browser"]` is the third marker: also Safari.
9. **`scripts/check-browser.py` gets `--browser`.** It lists the tests of the markers for this browser, runs exactly these, and fails when one did not run or when there are none. It stays Python because it exists: this is not a new tool.
10. **A test that shows a defect of Weave in Firefox stays red until the fix,** or gets its own issue and the marker `needs Chromium` with the number of that issue. It is not made weaker.
11. **Where browsers may differ, the test accepts each right result and nothing else.** Example: after "back" the page is either kept or loaded again, and in both cases the stream is open and the island works.

### A small suite for Safari

12. **Safari does not run the 222 tests.** Too many of them need what classic WebDriver does not have. It runs a small suite, about 15 to 20 tests, one or more for each risk of the matrix. The suite uses only navigation, expressions, clicks, typing and files. It runs in all three browsers.
13. **The server under test gives what the driver cannot see.** `TestServer` can record requests, and it can hold or drop a request to a path. For the violations it adds a `report-uri` of its own to the policy header, which changes the reporting and not the rules. The console of Safari stays unseen, and the record says so.
14. **The suite needs a page for each risk,** so there is a small app, `examples/qualify`. A person opens the same pages on a phone. The app needs no secret and no network.

### CI

15. **`test: browser (firefox)`** is a new job on `ubuntu-24.04`, beside the present one. The job of Chromium took 8 minutes on 2026-12-22. The Firefox job is expected to take about 8 to 12 minutes; nobody has measured that. It runs in parallel, so a pull request waits only for the difference.
16. It first runs without being in `gate`. After two weeks without a failure that has no cause in the code, it goes into `gate`.
17. **`test: browser (safari)`** runs on `macos-26` on a push to `main` and by hand, not on a pull request, and it is not in `gate`. A failure is an issue, not a blocked merge.
18. The versions of the browsers come from the runner image, as today. The log shows them.

## The matrix

"Auto" is a test in CI. "Manual" is a person with a device, with the steps below. "Exists" means that a test for Chromium is there today.

| Risk | Chromium | Firefox | Safari on macOS | iOS Safari | Android Chrome |
|---|---|---|---|---|---|
| **Hydration** | Exists | Auto, all tests | Auto, suite: no node is replaced, a click works | Manual M2 | Manual M2 |
| **Cookie:** `__Host-session`, `Secure`, `SameSite=Lax` | Auto, suite: sign in, load again, sign out, on `localhost` and `127.0.0.1` | Auto, suite | Auto, suite. Safari 27 is the first version that keeps `Secure` cookies on loopback hosts. For an older Safari the document says `not_secure()` or HTTPS. | Manual M1, on HTTPS | Manual M1 |
| **Policy and strict styles** | Exists | Auto, all tests | Auto, suite: the reports of `report-uri`, and the computed style | Manual M2, by eye | Manual M2, by eye |
| **bfcache with `event_source`** | Auto, suite: a real "back". The unit of restore exists with made events. | Auto, suite. An open stream: the page loads again. A closed stream: the page is kept. | Auto, suite. The test writes down whether the page was kept. | Manual M3 | Manual M3 |
| **Reconnect of `event_source`** | Exists | Auto, all tests | Auto, suite: the server drops the stream | Manual M3, airplane mode | Manual M3, airplane mode |
| **Input method in `<For>`** | Exists, simulated | Auto, simulated with `nsITextInputProcessor` | Manual M4 on a Mac. No driver can do it. | Manual M4 | Manual M4 |
| **Focus in `<For>`** | Exists | Auto, all tests | Auto, suite | Manual M4 | Manual M4 |
| **Enhanced form,** both encodings, and the focus after it | Exists | Auto, all tests | Auto, suite: `urlencoded` and a file | Manual M5 | Manual M5 |
| **Form without JavaScript** | Exists | Auto, all tests | Manual M5 on a Mac, JavaScript off in the settings | Not checked: it is the same HTML form | Not checked |
| **`new_version`** | Exists, with a test clock | Auto, all tests | Auto, suite: the server changes the version, and the page is loaded again from the history or asks on its timer | Manual M6 | Manual M6 |
| **Manifest and icons** | Exists: read without an error, installable | Auto: the link, the type and each icon can be decoded. No check of installation. | Auto: the same as Firefox. "Add to Dock" is manual M7 on a Mac. | Manual M7 | Manual M7 |

The simulated composition shows that Weave keeps the node and the text while an input method is open. It does not show how a real input method behaves. WebKit had another order of the key and composition events than the other browsers ([bug 165004](https://bugs.webkit.org/show_bug.cgi?id=165004)); whether Safari 27 still has it is part of M4.

### The iOS simulator

`safaridriver` can drive Safari in the iOS simulator (`platformName: iOS`, `safari:useSimulator`). It needs Xcode, which the macOS runner has. It could run the suite on iOS WebKit without a phone. It cannot show the home screen, a real keyboard or the suspension of an app. It is not tried yet, so it is its own work, and M1 to M7 stay.

## Manual steps on a phone

Write down for each step: the date, the device, the version of the system and the browser, the version of Weave, and what you saw. "Pass" needs each point.

**Before you start**

- Build a release: `weave build --release --manifest-path examples/qualify/Cargo.toml`, then start the server.
- Android: connect the phone with USB debugging, run `adb reverse tcp:3000 tcp:3000`, and open `http://localhost:3000` in Chrome. `localhost` counts as secure, so cookies and the installation work without a certificate.
- iPhone: open the app on an HTTPS address. An address such as `http://192.168.x.y:3000` is not enough: it is not secure, so the browser drops the `Secure` cookie. Where this address comes from is [question 5](#questions-for-the-maintainer).

**M1. Cookie.** Open `/cookies`. Tap "Sign in". The page shows the name. Load the page again: the name is still there. Close the tab, open the page in a new tab: the name is still there. From another site, tap a link to `/cookies`: the name is there (`SameSite=Lax`). Tap "Sign out", load again: no name.

**M2. Hydration and styles.** Open `/list`. The text "ready" appears. Tap "Add": one row appears. The coloured box is green. A red box means that the policy blocked the style.

**M3. Stream and "back".**
1. Open `/stream`. The number goes up each second.
2. Tap the link "Other page", wait 5 seconds, go back with the gesture of the system. In 5 seconds the number goes up again. Write down the text "kept" or "loaded again".
3. Go to the home screen for 60 seconds, then open the browser again. In 10 seconds the number goes up.
4. Turn on airplane mode for 10 seconds, then turn it off. In 15 seconds the number goes up.

**M4. Input method.** Use a Zhuyin or Pinyin keyboard, then a Japanese one.
1. Open `/list`, tap the field of the third row and start a word. Do not choose a candidate.
2. The list changes its order each 2 seconds. The keyboard stays open, and the underlined text stays.
3. Choose the candidate. The field has the word once, not twice, and it keeps the focus.
4. Start another word and press Enter to choose it. The counter "Enter sent" shows what the page got. Write down the number: 0 is right.
On a Mac, do the same in Safari with the input method of the system.

**M5. Forms.** Open `/form`. Send it empty: the error appears, the page does not load again, and the focus is on the wrong field. Fill it and send: the message appears once. Open `/upload`, choose a photo from the library and send: the page shows its name and size. On a Mac, turn JavaScript off in Safari and do both again: each answer is a full page.

**M6. New version.** Open `/version`. Start the server with another version. Go to the home screen for 10 seconds and come back. In 10 seconds the text "A new version is there" appears. Tap "Reload": the text is gone.

**M7. Home screen.**
- iPhone: in Safari, Share, "Add to Home Screen". The name and the icon are those of the app, and the icon has no black or white frame. Open it: there is no address bar. Do M1 again inside it.
- Android: Chrome menu, "Install app" or "Add to home screen". Chrome shows the installation with the name of the app, not only a shortcut. The icon fills its shape, and nothing important is cut off. Open it: there is no address bar, and the top bar has the theme color. Do M1 again inside it.
- Mac: Safari, File, "Add to Dock". The name and the icon are right.

## Costs

| Part | Cost |
|---|---|
| Firefox client | Estimate: 600 to 900 lines of Rust with the mock tests. The CDP client has about 1,500 lines without its tests in `tests/`. |
| Safari client | Estimate: 300 to 400 lines, because it does less |
| CI for a pull request | One more Linux job of 8 to 12 minutes, in parallel |
| CI for `main` | One macOS job. Estimate: 10 to 15 minutes, most of it the build. Standard runners are free for public repositories. In a private repository a macOS minute costs about 10 times a Linux minute. |
| Upkeep | Two more browsers whose version changes with the runner image |

The Safari client cannot be tried in Safari on a developer machine under rule 4. Its mock test runs anywhere. It can also be tried against `geckodriver` with a headless Firefox, which speaks the same classic protocol.

## What this does not show

- A pass in the suite is not a pass of all tests in Safari.
- Old versions. Only the versions of the runner image are tested.
- Windows, other browsers on iOS, Samsung Internet, and WebViews in other apps.
- Speed and memory on a phone.

## Questions for the maintainer

1. **Is an own BiDi client in Rust right for Firefox?** Proposal: yes. It adds no dependency and no Node or Python.
2. **May the Firefox tests use the privileged scope of Firefox?** Proposal: yes, for the three things of decision 6. Without it, JavaScript off needs a new browser start, and the composition and the focus are not tested.
3. **May CI use a macOS runner for Safari, only on `main` and by hand?** Proposal: yes, and not as a required check. The other choice is no automatic Safari check: then every Safari row of the matrix is manual.
4. **Does the Firefox job block a merge?** Proposal: yes, after two weeks of stable runs. It adds up to about 4 minutes of waiting to a pull request.
5. **How does an iPhone reach the app on HTTPS, and who has the phones?** Proposal: put `examples/qualify` on a host that the maintainer already has, for the time of the check. Nobody has to answer this before the automatic part starts.
6. **Is the WebKit build of Playwright wanted for headless WebKit on a developer machine?** Proposal: no, not now. Look at it again if the macOS job finds defects that are slow to fix without a local run.
7. **Is a third example app right,** in place of pages in `examples/guide`? Proposal: yes. `guide` shows how to write an app, and Lighthouse measures its pages.

## Draft sub-issues

They are not opened yet. Each one follows the order of `AGENTS.md`: tests first. 1 to 4 are in order. 5 can start after 1. 6 needs 5. 7 needs 6. 8 needs 5.

### 1. `refactor: a driver below Page in weave-browser-test`

- [ ] All commands of CDP are in one module. `page.rs` has no text of a CDP method.
- [ ] The public functions of `Page` and `TestServer` are the same, and no file below `examples/` changes.
- [ ] `tests/mock_cdp.rs` passes without a change of what it expects, and the 222 tests pass.
- [ ] `WEAVE_BROWSER` with an unknown value panics and names the known values. Without the variable it is Chromium.
- [ ] A method that a driver does not have panics with the name of the browser and the method. A test uses a driver that has nothing.

### 2. `feat: Firefox in weave-browser-test through WebDriver BiDi`

- [ ] With `WEAVE_BROWSER=firefox`, `Page` can open, load, load again, evaluate, wait, click, type, press a key, choose files and set the viewport.
- [ ] `document.hasFocus()` is `true` after `Page::open`.
- [ ] A script of `run_before_load` runs before the scripts of the page, also under a strict policy.
- [ ] Dropping the page leaves no process and no profile.
- [ ] A mock BiDi server tests an error answer, a time limit, a closed socket and an answer that comes late. These tests need no browser.
- [ ] Without Firefox, the message names `WEAVE_FIREFOX`.

### 3. `feat: requests, violations, scripts off and compositions in Firefox`

- [ ] `on_post`, `on_path` and `release_requests` hold, fail and answer a request. A held request reaches the server only after the release.
- [ ] `requests` has the method, the URL, the headers, the body and the kind. A page load has the kind `Document`, a `fetch` of a script does not.
- [ ] `cancelled` has a request that the page aborted, and not one that the test failed.
- [ ] `violations` has the form of decision 7 for a blocked script, style attribute and image. An entry that cannot be read is there in full.
- [ ] `status` is the status of the last page, also for 404 and after a redirect.
- [ ] After `disable_javascript` no script of the page runs, and `eval` still works.
- [ ] `compose` and `insert_text` give trusted composition events and the final text.
- [ ] `app_manifest` and `installability_errors` panic with a clear text.

### 4. `test: run the browser tests in Firefox in CI`

- [ ] The markers of decision 8 are in place and described in `AGENTS.md`. Each test with `needs Chromium` has a reason beside it.
- [ ] `check-browser.py --browser firefox` runs exactly the tests of its markers. A test of the script shows that it fails for a test that did not run, for an unknown marker, and for no tests.
- [ ] The job `test: browser (firefox)` passes. The log shows the version of Firefox and the number of tests.
- [ ] Each defect of Weave has a regression test and a fix, or its own issue.
- [ ] The time of the job is in the pull request.

### 5. `test: a qualification app and suite for every browser`

- [ ] `examples/qualify` has the pages `/cookies`, `/list`, `/stream`, `/form`, `/upload` and `/version`, a manifest and its icons, and the texts that M1 to M7 name.
- [ ] The suite has a test for each row of the matrix that says "suite", and passes in Chromium and Firefox.
- [ ] The suite uses only the functions of decision 12. A driver in test mode that has only these runs it.
- [ ] `TestServer` records requests, holds and drops a request to a path, and collects reports of the policy. Each has a test.
- [ ] After a real "back", the stream is open again, whether the page was kept or loaded again.

### 6. `feat: Safari in CI through safaridriver`

- [ ] A client of classic WebDriver passes a mock test: a new session, an error answer, a time limit, and the end of the session when a test panics.
- [ ] `WEAVE_BROWSER=safari` panics when `CI` is not set, before a program starts. A test shows it.
- [ ] The suite runs on `macos-26` on a push to `main` and by hand, one test at a time. The log shows the version of Safari.
- [ ] Each defect of Weave has a fix with a regression test, or its own issue.

### 7. `test: try the suite in the iOS simulator`

- [ ] The pull request says whether `safaridriver` can start a session in the simulator of the runner, with the log.
- [ ] If it can: the suite runs there on `main`. If it cannot: the matrix says so with the reason, and nothing else changes.

### 8. `docs: the browser matrix and its first record`

- [ ] `docs/operations/browsers.md` has the matrix, the steps M1 to M7 and a table of records: date, browser, version, system, version of Weave, result.
- [ ] Firefox and Safari have a record from CI, with a link to the run.
- [ ] iOS Safari and Android Chrome have a record, or the word "pending" with the steps.
- [ ] The texts about Firefox and Safari in `README.md`, ADR 0009, ADR 0020 and the operations document say what is now known. The notes of old versions stay as they are.

## Sources

Read on 2026-12-22.

- Runner images: [Ubuntu 24.04](https://github.com/actions/runner-images/blob/main/images/ubuntu/Ubuntu2404-Readme.md) (Firefox 161.0), [macOS 26](https://github.com/actions/runner-images/blob/main/images/macos/macos-26-arm64-Readme.md) (Safari and SafariDriver 27.2).
- Firefox: the [BiDi modules](https://github.com/mozilla-firefox/firefox/tree/main/remote/webdriver-bidi/modules/root) in its source.
- Safari: [About WebDriver for Safari](https://developer.apple.com/documentation/webkit/about-webdriver-for-safari) (one session at a time), the manual page `safaridriver(1)`, and the [release notes of Safari 27](https://developer.apple.com/documentation/safari-release-notes/safari-27-release-notes) ("Added support for secure cookies on loopback hosts").
- WebKit: the [BiDi protocol files](https://github.com/WebKit/WebKit/tree/main/Source/WebKit/UIProcess/Automation/protocol), `ENABLE_WEBDRIVER_BIDI` in [OptionsGTK.cmake](https://github.com/WebKit/WebKit/blob/main/Source/cmake/OptionsGTK.cmake), and [bug 281149](https://bugs.webkit.org/show_bug.cgi?id=281149) about `localhost`.
- [WebKitGTK MiniBrowser in web-platform-tests](https://web-platform-tests.org/running-tests/webkitgtk_minibrowser.html): no headless mode.
- Playwright: [browsers](https://playwright.dev/docs/browsers#webkit), and its [WebKit code](https://github.com/microsoft/playwright/tree/main/packages/playwright-core/src/server/webkit).
- GitHub: [prices of the runners](https://docs.github.com/en/billing/reference/actions-runner-pricing) and [free use](https://docs.github.com/en/billing/concepts/product-billing/github-actions).
