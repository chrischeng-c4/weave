# ADR 0029: browser tests in Firefox and Safari, and the check on phones

Status: accepted (2026-12-23, proposed 2026-12-22, [issue 174](https://github.com/chrischeng-c4/weave/issues/174), epic [168](https://github.com/chrischeng-c4/weave/issues/168)). Built so far: the driver below `Page` and `WEAVE_BROWSER` ([issue 179](https://github.com/chrischeng-c4/weave/issues/179)), and Firefox ([issue 180](https://github.com/chrischeng-c4/weave/issues/180) and [issue 181](https://github.com/chrischeng-c4/weave/issues/181)), and the tests of the workspace in Firefox ([issue 182](https://github.com/chrischeng-c4/weave/issues/182)), and the tools of decisions 12 and 13 in `weave-browser-test`, the app `examples/qualify` and its suite ([issue 183](https://github.com/chrischeng-c4/weave/issues/183)), and Safari, for the suite of `examples/qualify` ([issue 184](https://github.com/chrischeng-c4/weave/issues/184)). The maintainer answered the [questions](#decisions-of-the-maintainer).

## Context

Weave has 222 browser tests. All of them run in headless Chromium, through our own client of the DevTools protocol (CDP) in `crates/weave-browser-test` ([ADR 0009](0009-browser-tests.md)). The notes of v0.11.0 to v0.15.0 in [operations](../operations/README.md) say that Firefox and Safari were not tested, and those of v0.15.0 also name phones. Version 1.0 asks for a record of a check in Chromium, Firefox and Safari ([roadmap](../roadmap.md)).

The tests use one type, `Page`. The client below it does more than move and click. About 100 of the 222 tests need only navigation, JavaScript expressions, clicks, typing, the console and the violations of the policy. The others need one or more of these (counted by a script that reads the test code and follows its helper functions, so the numbers are close, not exact):

| Need | Tests | CDP today |
|---|---|---|
| The list of requests, or which ones the page cancelled | 49 | `Network`, `Fetch` |
| The HTTP status of the page | about 8 | `Network` |
| Hold, fail or answer a request | 19 | `Fetch` |
| Choose files | 14 | `DOM.setFileInputFiles` |
| JavaScript off | about 22 | `Emulation` |
| A script before the page loads, for example the test clock | about 55 | `Page` |
| Trusted key presses | 4 | `Input` |
| A viewport size | 2 | `Emulation` |
| An open composition of an input method | 1 | `Input.imeSetComposition` |
| The manifest as the browser read it | 1 | `Page.getAppManifest`, `Page.getInstallabilityErrors` |

149 tests also check that there is no violation of the policy, and many of them that the console is empty. So a driver that cannot see these two makes most tests weaker.

## What was measured

On 2026-12-22, on macOS, with a throwaway script and Firefox 162.0.2, headless, with a new profile. The same script gave the same results in Firefox 161.0, the version of the runner image, but on macOS and not on Linux. The script is not in the repository. No Safari and no WebKit was started.

| Question | Result in Firefox |
|---|---|
| Start until the BiDi socket is ready | 0.6 to 1.2 s. The first start of a new copy took about 6 s. |
| Connect with a plain WebSocket, without `geckodriver` | Works: `--remote-debugging-port 0`. The address is on standard error, as with Chromium. |
| Trusted click, choose a file, viewport, script before the page under a strict policy | Works |
| Hold, fail and answer a request; read the body of a post | Works (`network.addIntercept`, `network.addDataCollector`) |
| A request that the page aborts | `network.fetchError` with `NS_BINDING_ABORTED`. A request that the test fails has `NS_ERROR_ABORT`. There is no event while the test holds the request, and a closed `EventSource` counts as completed (measured on 2026-12-24, Firefox 161). The status of the channel in the privileged scope shows both at once. |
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
| **WebDriver BiDi, own client (chosen)** | One more protocol in our crate, on the `tokio-tungstenite` that is there. No new dependency and no driver program. Firefox is on the runner image `ubuntu-24.04`. | Every row of the table above, except the manifest | Installation: desktop Firefox has no such check. A real input method. |
| `geckodriver` with classic WebDriver | A driver program for each machine | Move, click, type, files | Hold or fail a request, the console, violations, scripts before the page |
| `fantoccini` or `thirtyfour` | The same, and more crates | The same | The same |
| Playwright | Node, and its own patched Firefox | Most rows | It is not the Firefox that people use |

### Safari and WebKit

| Option | Cost | Can test | Cannot test |
|---|---|---|---|
| **`safaridriver` on a macOS runner (chosen)** | A small client of classic WebDriver (HTTP and JSON). A macOS job. | The real Safari (27.2 on the images `macos-15` and `macos-26`), in an automation window that is like a private one | No headless mode, so it runs only in CI. One session at a time. Classic WebDriver has no command for intercepts, the console, JavaScript off, a script before the page, or a composition. Choosing a file is in the protocol, but Safari cannot read it (see below). |
| The WebKit build of Playwright, without Node | A download of about 115 MB for Linux, fixed by version and hash. Our client must speak the patched inspector protocol over a pipe. It has no stability promise. | Headless on Linux and macOS. The protocol has intercepts, JavaScript off, scripts before the page and files. | It is not Safari. Playwright itself says that features depend on the platform. The network code on Linux is not the one of Apple, so a result about cookies says nothing about Safari. No composition command was found. |
| The same build with the Playwright library | Node or Python in the browser tests, and a second set of tests | The same | The same |
| WebKitGTK with `WebKitWebDriver` | An `apt` package (2.52.6 on Ubuntu 24.04) and a virtual display: it has no headless mode | Classic WebDriver on Linux | It is not Safari. The same gaps as `safaridriver`. |
| BiDi in WebKit | Not known | Perhaps scripts before the page and the console: the protocol files have both | Intercepts: its `network` part has none. WebKitGTK and WPE turn BiDi on only with the experimental features. The source turns it on for the platforms of Apple, but the documentation of `safaridriver` does not name it. Nobody has checked if `safaridriver` 27.2 offers it. |

The facts about Safari and WebKit in this table come from documents and source code. What was measured in Safari is in the next section. See [Sources](#sources).

### What was measured in Safari

On 2026-12-27, on the runner image `macos-26` (macOS 26.7.3, Safari 27.2, safaridriver 27.2, 21625.2.8.18.4), with a throwaway script and workflow ([issue 184](https://github.com/chrischeng-c4/weave/issues/184) has the runs). The script is not in the repository. The rows about sessions without `Secure` and about "back" with `event_source` come from the suite itself. No Safari was started on a developer machine.

| Question | Result in Safari |
|---|---|
| Remote automation | On. A session starts without `safaridriver --enable`. The first session took 9 to 18 s, a later one about 4 s. |
| BiDi | Not usable. A session with `webSocketUrl: true` answers with `true`, not with the address of a socket. |
| Choose a file | **The file is chosen, but Safari cannot read it.** The name and the size are right, `file.arrayBuffer()` fails with `NotReadableError`, and a post has an empty body. The same in the home folder, `/Users/Shared`, `/private/var/tmp`, the temporary folders and the checkout. A file that the page makes (`DataTransfer`) is sent. |
| Element click, pointer action | Both give trusted `pointerdown`, `mousedown`, `mouseup` and `click`, also with coordinates that are not whole. A click does not give a button the focus. |
| Keys | Element keys and key actions type one key at a time, with trusted events, and replace a selection. Enter submits a form. |
| Focus and drawing | `document.hasFocus()` is true, the page is `visible`, two `requestAnimationFrame` callbacks run. |
| `execute/sync` | Waits for a promise. A thrown error and a syntax error are `javascript error` with the message. |
| A strict policy | **It applies to `eval` and `Function` of an injected script,** and the refused call makes a violation report. The script of the command itself runs. |
| `pageLoadStrategy: none` | `url` returns at once. |
| Back | **A script that Safari gets while it restores a page is lost, and the session then answers no command,** also not with a script limit of 5 seconds: 3 of 37 to 54 tries, after `history.back()` in a script and after the `back` command. With `pageLoadStrategy: normal`, safaridriver waits for the `back` command (0 of 90), not for `history.back()` in a script (3 of 48). |
| `Secure` cookie on plain HTTP | **Not kept,** on `127.0.0.1` and on `localhost`, with and without the name `__Host-` and `SameSite`. A cookie without `Secure` is kept: with sessions of `Sessions::not_secure()`, sign-in, a new load, sign-out and both ways of `Lax` work. The release notes of Safari 27 say "Added support for secure cookies on loopback hosts". That is not what was measured, so it can be the session of safaridriver; a normal window was not measured. |
| The script limit | Safari sets it with the `setTimeout` of the page. With the test clock in the page, `advance` ran it and the command failed with `timeout`. `script: null` is refused. |
| Pixels of a canvas | `getImageData` of a canvas with a decoded image fails with `InvalidStateError` on the runner. With `willReadFrequently` it reads the pixels. |
| Two sessions | The second one fails with `session not created`, also from a second safaridriver. |
| After a session | Safari stays, also after `DELETE` and after safaridriver was stopped. A new session works, also after Safari was killed. |
| Back with `event_source` | The page is kept, with an open and with a closed stream. |

**Known failure, cause unknown.** While each test started its own safaridriver, a start failed on the runner now and then, in tests of different pages:

- `POST /session` ended with `connection closed before message completed` ([the first run of the suite](https://github.com/chrischeng-c4/weave/actions/runs/52056624356)).
- `safaridriver stopped at start (exit status: 1)`, with no output, 0.8 s after the start, and without even a file of `--diagnose` ([a run](https://github.com/chrischeng-c4/weave/actions/runs/52084801023), [with diagnostics](https://github.com/chrischeng-c4/weave/actions/runs/52087402167)).
- `session not created`: it timed out while it looked for or started Safari (the run with diagnostics).

In 377 starts of one hour there were 2 failures.

What was tried on the runner, without finding the cause:

| Try | Result |
|---|---|
| The port held on `127.0.0.1` or `[::1]` before the start | safaridriver exits with status 1 and prints `Unable to start the server: Address already in use`. The `stopped at start` failure had no output. |
| The port in use as the local port of a client | safaridriver starts |
| 400 starts and stops, one right after the other | No failure |
| 87 sessions, each stopped as the guard does it | No failure |
| `[::1]` held, 150 starts | safaridriver never answered `/status` before it exited |
| The suite, 8 rounds in one job | 16 of 16 in each |
| Connections to the port while nothing listens there, 200,000 for each of 5 ports | No connection to itself |
| The port held, through the pipes of the test driver | The failure shows `Address already in use`. So the silent failure is not a taken port. |

Each failure that was seen with its place came right after the test before had stopped its safaridriver and killed its Safari. So one safaridriver for a program (decision 24) does that no more. **This removes a start that was not needed. It is not a second try, and the cause stays unknown.** A failure of the one start, or of a session, can still happen. **When the Safari job of `main` fails like this:** write the message, with the exit status when it has one, and the link of the run in an issue. Do not only run the job again.

With one safaridriver, [32 rounds of the suite](https://github.com/chrischeng-c4/weave/actions/runs/52094200035), in 4 jobs, had no failure: 576 sessions (18 in a round: two tests open a second one) from 32 starts of safaridriver. A round took 53 to 110 s, and 155 to 235 s before. This does not show that a start can no longer fail: there are far fewer starts.

### One interface for several drivers

| Option | For | Against |
|---|---|---|
| **`Page` stays, an enum of drivers below it (chosen)** | The tests do not change. Each driver is a module with its own mock test. | `Page` must say what a driver cannot do. |
| A trait with a type parameter on `Page` | Checked by the compiler | Every test and helper gets a type parameter |
| A second crate for each browser | No change of the present crate | Two copies of the waits and the failure texts |
| Use BiDi for Chromium too | One protocol | Chromium needs `chromedriver` or a JavaScript mapper for BiDi. The manifest and the composition stay CDP. It changes 222 tests that work. |

## Decisions

### The client

1. **`Page` stays the only type of the tests.** Below it is an enum with `Cdp`, `Bidi` and `Classic`. Waits, `describe` and the click rules stay in `Page`.
2. **Rust, no new tool.** Firefox needs only the WebSocket client that is there. Safari needs a few HTTP calls. Neither one is a reason for Node or Python.
3. **`WEAVE_BROWSER` chooses the browser:** `chromium` (the default), `firefox` or `safari`. `WEAVE_FIREFOX` names the program, as `WEAVE_CHROMIUM` does. An unknown value is a panic.
4. **`safari` starts only when the variable `CI` is set,** and is not empty, `0` or `false`. It opens a window, and a developer machine must not get one from a test run. The check comes before any program starts. `Page::open` with `safari` panics too: Safari has only the pages of `Page::open_basic`.
5. **A method that the driver does not have panics** and names the browser and the method. It never returns an empty list: a test would pass without a check.
6. **Firefox starts with the privileged scope on.** It is a throwaway profile that loads only the server under test. Only five things use it: the focus, a typed text, JavaScript off, the composition, and the requests that were stopped. BiDi types a text only as keys, one input for each character. The window can insert it as one input, with the same events as in Chromium. A small script in the window looks at the status of each open request every 10 ms, and tells the driver which one was stopped, and whether the page stopped it or was left. It also tells the status of a page that Firefox took from its copy, because BiDi has only the 304 of the server. And it fails a request in the way of a server that cannot be reached: after the command of BiDi for it, the page before stays. All this is also for the request that follows a redirect. Without it, a test that holds a request cannot see that the page aborted it. When BiDi gets a command or an event for one of them, use that. Firefox also gets a home folder of its own: it writes to the home folder even with a new profile, and it does not start when it cannot.
7. The text of a violation differs between browsers. `violations()` of Firefox gives the same form as today, `<directive> blocked <what>`, made from the log text. A test with a fixed text guards this form for each directive, also for `form-action`, `base-uri`, `require-trusted-types-for` and `trusted-types`. When a policy entry cannot be read, it is reported in full and not dropped. Firefox loads no icon of a page in the tests, also not one of a `<link>`. Under a strict policy it reports the request for `/favicon.ico` as a violation, and Chromium does not.
   - **The record of Firefox follows Chromium.** `requests` is in the order of the events: a request waits until the driver has read the body of the one before it. Chromium can tell of a request with a body after the one that follows it. The driver puts it in its place by its number. A frame that the policy blocked, a stylesheet or an image from the memory of the browser and a WebSocket are not in it, and no rule is for them. A URL has no fragment.
   - A page load that another page load replaces is `cancelled`. Any other request that ends because the page is left is not, also not for a moment, and also when the answer of the load keeps the page (204). Only the load of a frame differs, see the table. Firefox names a reason for each stop, but only some of them tell a script from a page that is left. For the others the script in the window waits up to 200 ms and looks if the page went away, or if the next page is on its way. A page that is there and whose end still comes, for example with a part that loads, counts as a request of itself: it is not `cancelled` when it is left.
   - A request that the server ended, cut or confirmed (304) is not `cancelled`. Firefox stops some of these itself when they are over, for example the stream of an `EventSource`, and says their end a second time. Only the first end counts.
   - `status()` is the one of the page itself, in both browsers: not the one of a frame, and not the 304 for a copy.
   - Firefox writes no line for a load that failed. The driver adds the one of Chromium, `error: Failed to load resource: …`. If not, a test that wants an empty console does not see a missing file. For a page or a frame that cannot be reached, the browser shows a page about it, and there is no line in both browsers.
   - **What the page did before a method returns is in the record,** as long as the page is there. The exceptions are in the points below. A browser can answer while the page still works: the value of a promise and the event of an input leave the page before the next listener of the same event runs. So the driver asks the page again before `eval`, `wait_for`, `click`, `press`, `insert_text`, `type_into`, `compose` and `set_files` return.
     - Firefox needs four questions, one after the other. It does not send an exception at once: it puts a task for it in the queue of the page. The first question can be in that queue already while a handler still works, and then its answer comes before the exception. Some lines need more tasks, each one put there by the one before. Measured on 2026-12-24 in Firefox 161, with a chain of tasks in the page, 25 times for each kind and with the same result each time: an exception comes after one task, a violation after two, and a promise that fails without a `catch` after three. A line of `console` comes at once. So the answer to the fourth question comes after all of them. The driver does not wait for a timer in the page: when the page is left, Firefox never answers such a wait.
     - Chromium sends an exception at once, so one question is enough. `wait_for` needs none there. A promise that fails without a `catch` can still come a moment later.
     - An error as the answer means that the page is gone, and the method returns.
     - **What a handler does after it started a page load can be lost for ever, in both browsers.** Example: a handler sets `location.href`, works for 5 ms or more, and then throws. When the answer of the server comes in that time, the next page takes the place of the old one, and the browser never sends the exception (measured on 2026-12-24 with a fast server: with 20 ms or more it was lost in most tries or in all, and without work between the two in none). In Chromium a promise that fails without a `catch` right after `location.href` can be lost too. An empty console after such a click does not show that the handler was right. To test the handler, hold the load of the next page with `on_path`: then the old page stays until the release. The driver cannot do this by itself, because Chromium gives no answer while the next page is on its way.
     - The violation of a frame that the policy blocks can come later in both browsers, because another process takes part. Use `wait_for_violation` for it.
     - **No answer is a failure.** After 20 seconds, the limit of each command, the method panics and says that the console and the violations can be incomplete. Before, the driver went on after 1 second without a word.
     - There is one exception, in Chromium: it gives no answer while the next page is on its way, for example when the test holds its load. After 1 second the method returns then. What the old page does after that comes later.
     - Firefox runs a frame of another site in a process of its own, with a queue of its own. So the driver asks each frame of the page the same questions. With questions to the page alone, an exception of such a frame came too late in 13 of 20 tries, and a promise that fails in 17 of 20. With questions to the frame too, none did (measured on 2026-12-24 in Firefox 161).
     - A page that still streams answers as each other page. In Firefox 161 no exception and no failed promise came late in 40 tries each.
   - **A click waits until the page is drawn.** Before that, a mouse event can be lost. The driver asks the browser for a clear sign, after it scrolled to the element:
     - Chromium: an answer after two callbacks of `requestAnimationFrame`, one after the other. The driver asks in a world of its own, so a page that replaces `requestAnimationFrame` changes nothing. After them no click was lost, also not one into a new frame of another site right after its `load` (0 of 56; 14 of 15 without a wait, and 10 of 116 with a wait of 20 ms). With an open `<select>` the callbacks come too. Behind another tab they come only because the driver turns on `Emulation.setFocusEmulationEnabled` for each page: the page then counts as visible. Without it the page was `hidden`, and no callback came in 5 seconds (measured on 2026-12-24 and 2026-12-25 in Chrome 159).
     - Chromium after `disable_javascript`: a screenshot of the page, and only then. No callback runs there, and the browser can answer a screenshot only with a drawn page. The page sees nothing of it: no event, and no other size. It must be the one of the whole page: after a screenshot of a part (`clip`) 10 of 177 clicks into a new frame of another site were lost.
     - A screenshot for each click is no good: it costs about 50 ms and work for the whole computer. On an overloaded one the browser gave no answer to it for 20 seconds in 1 of 9 runs of a test.
     - Firefox: two callbacks of `requestAnimationFrame`, one after the other, in the world of the driver. The second one shows that the frame of the first is over. That world runs them also after `disable_javascript`. The page must not wait for a promise here, because Firefox never answers it when the page is left. So the callback sets a value, and the driver looks at it again and again. Behind another tab a callback comes about once per second.
     - Without the sign, the click panics after the time limit of the page, and says which sign did not come. It does not go on.
     - Before, the driver waited for an entry of the type `paint`. Firefox has none for a page without a text and without an image, for example with only one `<input>`, so `click` and `type_into` panicked there. No other part of the driver uses these entries.
     - After that, the click still waits until the element stays in its place.
   - **An input goes to the frame that it is for.** BiDi gives a mouse event or a key to the process of the page, and it does not reach a frame of another site. For the mouse, the setting `remote.events.async.mouse.enabled` changes this: Firefox gives the event to its window and looks for the target itself, as for a real mouse. So a frame with a border or with padding, a scaled one and one in a shadow root work too. The driver does not compute a point in a frame. It turns the setting on only while the page has a frame in another process. If not, the event goes to the page itself, because in the window an open menu takes each click: after a click on a `<select>`, every later click was lost without a word. For a page with such a frame, the driver closes the open menus before a click. For a key and a text, the driver asks the window which frame has the focus, and gives the input to that one.
   - **A request that Firefox starts again is one request.** When a service worker saw a request and gave no answer, and then the server cannot be reached, Firefox starts the same request a second time, with the same id. That start can come before the end of the first one. The page sent it once. The driver keeps one entry in `requests` and one line in the console, and `PostRule::Fail` is for both starts.
   - `set_files` without a file empties the field, with the events `input` and `change`. The command of Chromium does nothing then, so the driver does it with a script. Its events are not `isTrusted`, see the table.
   - `exception` is only for what a script threw. The other errors of the browser have the level `error`.
   - A message of the browser that cannot be read has a line in the console, in both browsers. A request must not wait for ever because of it: Firefox goes on with it. Chromium writes a body that is no text in a form that is no JSON. The driver repairs this form, so the request is recorded and has its rule.
   - A composition does not outlive its page. Firefox can keep it, and the driver ends it before the next input.
   - **Firefox does not use the network of Mozilla in a test.** It loads settings, lists and a part of itself from there in the first seconds, and after about 20 seconds plugins for videos, also from other companies. Three settings of the profile and the variable `MOZ_REMOTE_SETTINGS_DEVTOOLS` turn this off. Before, Firefox 161 sent about 40 requests in the first seconds. Now an idle one looked for no host but `localhost` in 150 seconds.
   - **After `disable_javascript`, `eval` runs in a world of its own.** In the page no callback runs, so a promise with a `then` would never end. That world has the names of the page: its values on `window`, the elements with an `id`, and the frames, forms and images with a `name`. An element is the same one by each of its names.

   These differences are known, and they stay. Firefox gives no sign, or the text or the behavior is that of the browser. The list can grow: when a test finds another one, it goes here or gets fixed.

   | What | Chromium | Firefox |
   |---|---|---|
   | A script cancels only the reader of a body (`reader.cancel()`) | cancelled | The request stays open until the page is left. Use an `AbortController`. |
   | `console.groupEnd()` and `console.clear()` | a line | no event, so no line |
   | `console.log('%s', 'a')` | `log: %s a` | `log: a`. Firefox gives only the finished text. |
   | An error in the console | with the place in the script | only the message. An object beside it has the number of its fields, as in `Object(1)`. |
   | The name of a problem in the network | `net::ERR_CONNECTION_REFUSED` | `NS_ERROR_CONNECTION_REFUSED` |
   | A script or a stylesheet with the status 404 | cancelled | done |
   | A request to another origin that needs a question first (`OPTIONS`) | Only the question, until the answer allows the request | The request, then the question |
   | `setTimeout` and an event listener in `eval` after `disable_javascript` | do not run | run |
   | What the scripts of the page made, in `eval` after `disable_javascript` and before the next page: a value on an element (`line.own = 5`), a method or a getter of an object | there | not there. The world of `eval` does not see it. |
   | A frame that goes to another page while its request is open | cancelled | not finished. Firefox gives the same reason as for a page that is left. |
   | A frame that still loads when the page around it is left | cancelled | not finished, as the other requests of the page |
   | A `fetch` with `keepalive` that a script stops | cancelled | not finished. Firefox gives it no window, and each other value is the same as for a request of a `blob:` worker. A guess would make such a request `cancelled` when the page is left. |
   | A script that the browser still has from a page before, for example the second load of a page with islands | not in `requests`, and no rule is for it | a request each time, and a rule works. The server gets none in both. Firefox does not say before the answer that it has the file. |
   | The icon of a page (`<link rel="icon">`) | a request, or a violation | nothing |
   | What a handler does after an `alert` | the method that caused it gets no answer and panics after 20 seconds | the handler goes on, and what it does then can come to the record after the method returned |
   | What a handler does after a request with `XMLHttpRequest` that is not `async` | in the record when the method returns | can come later. Firefox answers while the handler waits for the request. |
   | `eval` and `goto` while the test holds the load of a page, for example a form | no answer: the test panics after 20 seconds | work |
   | A `fetch` to a port that browsers block | a line in the console | no line |
   | A prefetch that the policy blocks | a cancelled request | a violation |
   | An answer of the test with a status that no standard has, for example 419 | the request gets no answer | the request gets it |
   | A preload of a font that the policy blocks | a violation and a line in the console | nothing |
   | `type_into` for a field that takes no text, for example a date | does nothing | panics after 5 seconds |
   | The load of a frame from another site, in the text of a failed check | not finished | done |
   | `globalThis === window` in `eval` after `disable_javascript` | true | false |
   | A download | cancelled, or not finished for a link with `download` | done |
   | A `fetch` with `redirect: 'manual'` | cancelled | not cancelled |
   | A request that a service worker answers | not in `requests` | done. No rule has an effect in either one. |
   | What a frame of another site does: its requests, its console and its violations | not in the record, and no rule is for it. Such a frame is a target of its own, and the driver uses only the one of the page. | in the record |
   | The first click into an `<object>` of another site | reaches it | can reach the page around it, in about half of the tries, also after a second. Firefox 161 finds the object only when the page is drawn again after its load (then 46 of 46). An `<iframe>` has no such problem: none of 161 clicks was lost after the wait (2026-12-24). |
   | A click on an element whose middle is outside of the viewport after scrolling, for example with `left: -500px` | does nothing | panics: the point is out of bounds |
   | A key after a click on the border or the padding of a frame of another site | goes to the page | goes to the frame. The click gives it the focus. |
   | `isTrusted` of the events when `set_files` empties a field | false | true |
   | `set_files` without a file, for a field that is empty already | nothing | an event `cancel` |
   | `eval` of `location`, `document` or the `options` of a `<select>` | an object with the fields | `{}`. BiDi gives no fields for an object of the browser. Ask for the field itself. |
   | `eval` of a `BigInt`, a `Proxy`, a typed array or an `ArrayBuffer` | `null` or an object | panics: the value has no JSON |
   | `eval` of `-0` | `null` | `0` |
   | Back to the answer of a form post | sends the post again | takes the page from its memory: no request. This is the behavior of each browser, not of the driver (Chrome and Firefox 161, 2026-12-24). |
   | The same violation from the same line, more than once | one entry | one for each |
   | `reportError` with a text | `exception: …` | `error: …` |
   | More lines in the console | for a `fetch` with `redirect: 'error'` | for a module with the status 404, and for a font that the policy blocks |
   | A stylesheet that is refused for its type (`nosniff`) | cancelled | failed |
   | An `<object>` with an image, in the text of a failed check | done | not finished |
   | A page load with the answer 204 | cancelled | not finished |
   | Back to a page with a status of 400 or more | loads it again, with its status | takes it from its memory: no request, and `status()` stays |
   | A cookie with `SameSite=None` and without `Secure`, or a page without an encoding | no line | a line in the console |
   | A `fetch` that followed a redirect and is aborted then | cancelled | not finished. Firefox keeps the request open: the server sees no end either. |
   | An image or a frame that a script stops while the next page is on its way, or less than 200 ms before or after the start of a page load | cancelled | not finished, as if the page had been left |
   | The open requests of a page when the load of the next page starts, for example one that the test holds | go on until the next page is there | end at once. The old page is still there: its `fetch` rejects, and what it stops later is not `cancelled`. |
   | A `fetch` without a `catch` that is open when the page is left | nothing | a line `exception: TypeError: NetworkError …` |
   | A page that streams less than about 1 KB | the part is there | the part can come only with more bytes |
   | `press` while a composition is open | the page gets the key, also `Enter` for the form | panics. Firefox drops the key and says nothing. |
   | A click into the field of an open composition | the composition stays | it ends |
   | A text file in a form (`FormData`) in `body` | without the content of the file | with it |
   | A page that cannot be reached, in the text of a failed check | done, because the page about the error is there | failed |
   | The headers that the network part adds, for example `Host`, `Accept-Language`, `Content-Length` and `Sec-Fetch-Site` | not there | there |
   | The body of a request that is no text | its bytes have different signs in the two browsers | each wrong byte is U+FFFD |
   | An `EventSource` that the server refuses or ends with 204 | the line for the status, and nothing for 204 | also a line of Firefox: `can’t establish a connection to the server` |
   | A request of a worker that is stopped | not finished | not finished. This is alike, but it hides that the worker stopped it. |
   | The console of a worker | `info: …` and `error: …` with the URL | `log: …` and `exception: …` |
   | `compose` and `insert_text` when no field has the focus | does nothing | panics after 5 seconds |
   | A function, a symbol, an object of a class, a `Proxy`, an `ArrayBuffer` or a typed array in the console | its content, for example `Symbol(a)` or the name of the class | only the type, for example `symbol` or `Object`. BiDi does not give the content. A date has the ISO form. |
   | An answer that the browser refuses to a script of another origin (CORS) | failed, with a second line `Failed to load resource` | done, because the request did end. The line about the refusal is there in both. |
   | A manifest that the policy blocks | a violation | nothing: BiDi gives no message about it |
   | A `fetch` that is aborted in the same task | no request | a request that is cancelled: Firefox had already begun it |
   | A field after `reload` | empty | keeps its text, as for a person |
   | The `open` of an `EventSource` whose server has sent no byte of the body | at the headers | with the first byte. This is the behavior of the browser, not of the driver (checked without it). |
   | `location.replace` in the task of a `pushState` or a `replaceState`, inside `popstate` or after it | replaces the entry | adds an entry. The scripts of Weave call it in a task of its own. |
   | A cut-off body of an answer with a status of 400 or more, for `fetch` and `XMLHttpRequest` | a network error | the part that arrived, without an error (checked without the driver) |
   | A `fetch` that waits when a page load starts that leaves the page where it is (204) | goes on | ends with a `TypeError`. A download or a link for another program does not end it. A `fetch` with `keepalive` goes on, so an enhanced form uses it in Firefox ([ADR 0011](0011-server-functions-and-progressive-forms.md), decision 18). In Firefox such a request does not go to a service worker, so a page that one controls sends without it. A post over the quota of `keepalive`, 64 KiB for the bodies of a document that are on their way, is sent without it and still ends. So does a request that an island makes without it. |
   | A 413 that the server sends before it read a body far over the limit | the page reads it | the connection is reset: `NS_ERROR_NET_RESET`, also without the driver ([issue 235](https://github.com/chrischeng-c4/weave/issues/235)). Weave reads the rest of such a body before it answers, up to a bound of about 20 times the limit ([ADR 0038](0038-refused-request-bodies.md)). |
   | Forward while a `location.replace` from `popstate` still loads | drops the load | does not drop it, so the page of Back replaced the one that is shown ([issue 242](https://github.com/chrischeng-c4/weave/issues/242), checked without the driver). The scripts of Weave call `window.stop()` then ([ADR 0031](0031-soft-navigation.md), decision 21). |
   | A page load that waits and is then dropped | the event streams and the running requests of the page go on | they have ended already, the stream without an `error` event ([issue 242](https://github.com/chrischeng-c4/weave/issues/242)) |
   | Entries that one document made with `pushState`, after a new document was loaded for one of them | each entry shows its page | the kept document of one entry can show at another one ([issue 242](https://github.com/chrischeng-c4/weave/issues/242), checked without Weave). The scripts of Weave reload then ([ADR 0031](0031-soft-navigation.md), decision 15). |
   | Forward to a document that a `location.replace` in `popstate` left | loads the page | shows the kept document, with no `popstate`. The scripts of Weave reload then ([ADR 0011](0011-server-functions-and-progressive-forms.md), decision 16). |

### Which tests run where

8. **The marker says which browsers a test needs.** `#[ignore = "needs Chromium or Firefox"]` runs in these two. `#[ignore = "needs Chromium"]` stays for a test that only Chromium can run, with the reason in a comment. `#[ignore = "needs any browser"]` runs in Safari too.
   - **The default is `needs Chromium or Firefox`.** A test keeps `needs Chromium` only when it needs a function that only Chromium has, and a comment above the marker names that function. The other case is a test of a large defect that has its own issue: the comment names the issue, and the test gets the default again with its fix (decision 10). A failure in Firefox alone is not a reason: first find out if it is a defect of Weave, a test that expects the behavior of Chromium, or a function that the driver does not have.
9. **`scripts/check-browser.py` gets `--browser`.** It lists the tests of the markers for this browser, runs exactly these, and fails when one did not run or when there are none. It stays Python because it exists: this is not a new tool.
10. **A test that shows a defect of Weave in Firefox stays red until the fix,** or gets its own issue and the marker `needs Chromium` with the number of that issue. It is not made weaker.
11. **Where browsers differ, a test asserts the known result of each browser.** Example: after "back" to a page with an open stream, Chromium must have kept the page, and Firefox must have loaded it again. Only where the result of a browser is not known, the test accepts each right result and writes down which one it was. In every browser the stream is open and the island works. So the tests of [ADR 0019](0019-server-sent-events.md) stay as strict in Chromium as they are.

### A small suite for Safari

12. **Safari does not run the 222 tests.** Too many of them need what classic WebDriver does not have. It runs a small suite, about 15 to 20 tests, one or more for each risk of the matrix. The suite uses only navigation, expressions, clicks, typing and files. It runs in all three browsers. In Safari `set_files` panics (decision 23).
    - A test of the suite opens its page with `Page::open_basic`, also in Chromium and Firefox. Such a page has `goto`, `reload`, `back`, the expressions and waits (`eval`, `wait_for`, `expect`, `ensure`, `mark_window`, `window_is_marked`, `describe`), `click`, `type_into`, `press` and `set_files`. Every other method panics with the name of the browser and the method, so a test cannot start to use something that Safari does not have. This includes `console`, `violations`, `status`, the requests, `run_before_load`, `disable_javascript`, `set_viewport`, `compose` and `insert_text`. The text of a failed check still shows what the driver recorded.
13. **The server under test gives what the driver cannot see.** `TestServer` records the requests with their headers, holds or refuses a request to a path, and cuts an answer that is open, such as a stream. It gives its URL with `127.0.0.1` and with `localhost`, which are two sites for a browser. For the violations it adds a `report-uri` of its own to the policy header, which changes the reporting and not the rules. The console of Safari stays unseen, and the record says so.
    - `TestServer::watch` makes such a server. `TestServer::start` is as before, and on its server the methods below panic.
    - `received` gives the requests in the order of their arrival: the method, the path with its query, and the headers. `wait_for_received` waits for a number of requests to a path. The reports of the policy are not in it.
    - `hold` and `refuse` are for a path, with each method and any query. A later rule for a path replaces the one before. `release` sends the held requests to the router and removes all rules. A refused request gets no answer: the server closes the connection, and the page sees a network error.
    - `cut` closes the connection of each request to a path that the server still answers, or holds, and gives their number. It panics when there is none, so that a test cannot pass without a cut.
    - The server closes each connection after one answer, so a connection has one request, and a cut ends one request. A server of `TestServer::start` keeps its connections.
    - **A refused request can be recorded more than one time.** Chromium sends a request again, without a word, when its connection closes without an answer and it had used the connection before ([issue 236](https://github.com/chrischeng-c4/weave/issues/236)). A connection that it had only opened in advance counts too: measured in a test of the crate, 4 requests for 3 fetches. So a test asserts that a refused request came and that the page saw the error, not how often it came. The same can happen to a held request that is cut.
    - `localhost_url` gives the URL with `localhost`. The server listens on `127.0.0.1` and, when the machine has it, on `[::1]` with the same port, because a browser can try `::1` first for `localhost`. If another program has the port on `[::1]`, the server takes another port.
    - `reports` and `wait_for_report` give the reports of the policy: the directive, what was blocked, the page, whether the policy only reports, and the whole report. The server adds its URL to the `report-uri` of each policy of each `content-security-policy` and `content-security-policy-report-only` header. A `report-uri` of the app keeps its URLs and gets one more. **A `report-to` directive is removed**, because a browser that has it ignores `report-uri`. So on this server the app gets no reports through `report-to`. Nothing else in the policy changes.
    - **No report is not proof.** A report can still be on its way, and nothing says when the last one is there. So the suite checks what the policy does to the page, for example a computed style, and uses the reports to find what was blocked.
    - A `report-uri` that is no ASCII is replaced: a browser ignores it.
    - **No report comes for a policy in a `<meta>` element:** a browser ignores `report-uri` there. A header that a browser takes from its cache has the same change, because the server made it.
14. **The suite needs a page for each risk,** so there is a small app, `examples/qualify`. A person opens the same pages on a phone. The app needs no secret and no network. For the tests, `/version` can load the test clock (`CLOCK`) as a script of the page, because Safari has no script before the page.

    The app is a tool for testers, not a product screen: plain HTML, a small stylesheet, buttons of at least 48 px, and no Surface component. It listens on `127.0.0.1:3000`, or on `WEAVE_ADDR`, as the other examples do. It has no data on disk.

    | Page | What it has |
    |---|---|
    | `/` | A link to each page. Each other page has a link back here. |
    | `/cookies` | A fake sign-in, and the page says so. "Sign in" starts a session for the fixed name "Ada", and "Sign out" ends it. The forms are sent by the browser (`data-weave-reload`). The session cookie is the one of Weave, `__Host-session` with `Secure`. Only a test can start the app with `Sessions::not_secure()` (`Options::sessions_not_secure`), for Safari. Its key is random for each start of the server, so a restart signs everybody out. |
    | `/list` | "ready" once the island runs, a button "Add", a counter "Enter outside a composition" and rows with one field each. The list moves its last row to the front each 2 seconds. A coloured box is red by `style.css` and green by the component style of the island. The policy has `strict_style_attributes`. |
    | `/stream` | A number that goes up with each event of `/api/ticks`, one each second. The page counts them, so a number goes on after a new connection. A line says "not left yet", "kept" (`pageshow` with `persisted`) or "loaded again" (the navigation is `back_forward`). A button "Stop the stream" closes it, for the case of a closed stream. A link "Other page" goes to `/other`. |
    | `/form` | One field "Message", sent urlencoded by the enhanced form script. An empty field gives 422 with the error. A message gives a redirect to `/form?sent=1`, which says once that it was sent. |
    | `/upload` | One file field, sent as `multipart/form-data` by the same script. The answer shows the name and the size. The content is not stored. A form that was not sent says "Not sent" with the status, for example 413 over the limit. |
    | `/version` | The version of the page, and an island with `new_version`: the text "A new version is there" and a link "Reload". |

    - `/form` and `/upload` show "loaded at …" with the time to the millisecond. An island outside of `<main>` sets it, so the swap of an enhanced form keeps it, and a load of the page changes it. Without JavaScript the line says that no script ran.
    - **The limit of a body is 20 MiB only on `/upload`.** `App::body_limit` is one for the whole app, so it is 20 MiB, and a middleware of the app holds each other path to 1 MiB: 413 for a declared length over it, and a body without a length is cut there.
    - `QUALIFY_VERSION` sets the version (`Version::new`). Without it, the version is `Version::build()`.
    - The test clock is not a part of the app. The function that makes the app takes a script for the head of `/version`, and only a test gives one. `main.rs` gives none.
    - The icons are simple images that were made for this app: a full square without a frame, with the mark inside the safe circle of a maskable icon.

### CI

15. **`test: browser (firefox)`** is a new job on `ubuntu-24.04`, beside the present one. The job of Chromium took 8 minutes on 2026-12-22. The estimate for the Firefox job was 8 to 12 minutes. With all packages ([issue 182](https://github.com/chrischeng-c4/weave/issues/182)) it took 27 minutes on 2026-12-25, 14 of them in the browser tests of `events`. The job of Chromium took 16. Its time limit is 60 minutes. It runs in parallel, so a pull request waits only for the difference. Since [issue 182](https://github.com/chrischeng-c4/weave/issues/182) it runs the tests of all packages, so it also needs the `wasm32-unknown-unknown` target and the same `wasm-opt` as the job of Chromium.
16. It first runs without being in `gate`. After two weeks without a failure that has no cause in the code, it goes into `gate` (sub-issue 9).
17. **`test: browser (safari)`** runs on `macos-26` on a push to `main` and by hand, not on a pull request, and it is not in `gate`. A failure is an issue, not a blocked merge. It has its own file, `.github/workflows/safari.yml`, so that its triggers are not those of `ci.yml`.
18. The versions of the browsers come from the runner image, as today. The log shows them. The image `macos-26` has remote automation on, so the job does not run `safaridriver --enable`. If a new image has it off, the session fails with the message of safaridriver.

### The client of Safari

19. **Classic WebDriver over the `hyper` client** that the workspace has. Each command is one request. The core takes the address of a driver, so the mock tests run on each computer. A new session has a limit of 60 seconds and each other command 20 seconds. The script limit of the session is 1000000007 milliseconds, a value that no app writes by chance. Safari sets the limit with the `setTimeout` of the page, and `CLOCK` gives a timer of exactly this value to the browser, and no other: the tests of an app can have timers that are longer. An error names the command, and the `error` and `message` of WebDriver. No answer is a failure.
20. **`eval` takes one expression.** The driver sends `return (<expression>);` as the script of `execute/sync`, because the policy of the page refuses `eval` (measured above) and a refused `eval` adds a violation report. A list of statements is a syntax error there. A test that has one uses the comma operator, in each browser.
21. **A click is a pointer action at the point, a text and a key are key actions.** A click waits for two callbacks of `requestAnimationFrame` and reads a value that the second one sets, as in Firefox. `type_into` types key by key.
22. **The session has `pageLoadStrategy: normal`, and "back" is `Page::back`,** the `back` command of WebDriver (measured above). `history.back()` in `eval` can leave the session without an answer. Chromium and Firefox run `history.back()` for it, as before. So `goto`, `reload` and `back` of Safari wait for the load, with the limit of 20 seconds of each command.
23. **`set_files` panics in Safari,** because a file of safaridriver cannot be read (measured above): a test would send an empty file and could pass. The upload tests make the file in the page in Safari, with `DataTransfer`, and the test prints that the file is not one of the disk. A file that a person chooses stays M5.
24. **One safaridriver for a test program, and one session at a time.** The first test that needs Safari starts safaridriver. It stays, with its place and its guard, until the test program ends or is killed. Then the guard stops it and the Safari that has `--automation`, as for the other browsers ([ADR 0034](0034-browser-limit-and-cleanup.md)). That is each such Safari of the user, also one of another tool, which is why this runs only on a runner. When all is well, nothing stops safaridriver or Safari between two tests. So the suite checks in Safari that a new session does not send the cookie of the session before it. Other storage is not checked.
    - Each page is its own session, and dropping it deletes the session, also in a panic. The next page of the program waits for that. A test has one Safari page: a second one on the same thread panics. A second one on another thread cannot be told from another test, so each wait ends with a panic after 10 minutes.
    - When safaridriver ended by itself, the next command of the test that uses it fails with its exit status and what it printed since it started. The next page starts a new one and says so on standard error. The same after a session that did not start, also one that the test gave up, or did not end: such a driver can stay busy. No test is run a second time.
    - One place for Safari on a computer: a lock of its own. So a second test program waits until the first one ends. The guard sees the end of its program by its pipe, as in decision 5 of ADR 0034, with the same limit.

## The matrix

"Auto" is a test in CI. "Manual" is a person with a device, with the steps below. "Exists" means that a test for Chromium is there today.

| Risk | Chromium | Firefox | Safari on macOS | iOS Safari | Android Chrome |
|---|---|---|---|---|---|
| **Hydration** | Exists | Auto, all tests | Auto, suite: no node is replaced, a click works | Manual M2 | Manual M2 |
| **Cookie:** `__Host-session`, `Secure`, `SameSite=Lax` | Auto, suite: sign in, load again and sign out on both hosts. A link from the other host sends the cookie, a form post from it does not (`Lax`). | Auto, suite | Auto, suite, in a session of safaridriver: the `Secure` cookie is not kept on plain HTTP. Then sign in, load again, sign out and both ways of `Lax` with a cookie without `Secure`. The `Secure` cookie: M1 on a Mac, on HTTPS. | Manual M1, on HTTPS | Manual M1 |
| **Policy and strict styles** | Exists | Auto, all tests | Auto, suite: the reports of `report-uri`, and the computed style | Manual M2, by eye | Manual M2, by eye |
| **bfcache with `event_source`** | Exists: a real "back" with `event_source`, and with the stream of `weave dev`. The page must be kept. | Auto, suite. An open stream: the page loads again. A closed stream: the page is kept. | Auto, suite. The page is kept, with an open and with a closed stream. | Manual M3 | Manual M3 |
| **Reconnect of `event_source`** | Exists | Auto, all tests | Auto, suite: the server drops the stream | Manual M3, step 4 | Manual M3, step 4 |
| **Input method in `<For>`** | Exists, simulated | Auto, simulated with `nsITextInputProcessor` | Manual M4 on a Mac. No driver can do it. | Manual M4 | Manual M4 |
| **Focus in `<For>`** | Exists | Auto, all tests | Auto, suite | Manual M4 | Manual M4 |
| **Enhanced form,** both encodings, and the focus after it | Exists | Auto, all tests | Auto, suite: `urlencoded`, and `multipart/form-data` with a file that the page makes. A person who chooses a photo: M5 on a Mac. | Manual M5 | Manual M5 |
| **Form without JavaScript** | Exists | Auto, all tests | Manual M5 on a Mac, JavaScript off in the settings | Not checked: it is the same HTML form | Not checked |
| **`new_version`** | Exists, with a test clock | Auto, all tests | Auto, suite, with the test clock in the page: the timer asks, and the signal is true after three equal answers. A real sleep is M6 on a Mac. | Manual M6 | Manual M6 |
| **Manifest and icons** | Exists: read without an error, installable | Auto, suite: the link, the type and each icon can be decoded. No check of installation. | Auto, suite: the same as Firefox. "Add to Dock" is manual M7 on a Mac. | Manual M7 | Manual M7 |

No cell of iOS Safari is "Auto". The suite was tried in the iOS simulator and it did not pass reliably there ("The iOS simulator" below).

The simulated composition shows that Weave keeps the node and the text while an input method is open. It does not show how a real input method behaves. WebKit has another order of the key and composition events than the other browsers. A change of the order ([bug 311717](https://bugs.webkit.org/show_bug.cgi?id=311717)) was switched off again ([bug 317127](https://bugs.webkit.org/show_bug.cgi?id=317127)), and a wrong Enter with a Chinese input method is reported for Safari on macOS 27.0 ([bug 324380](https://bugs.webkit.org/show_bug.cgi?id=324380)). So expect the old order in Safari 27. M4 records what happens.

### The iOS simulator

**The suite does not run in the iOS simulator.** `safaridriver` can start a session there, but the suite did not pass reliably ([issue 185](https://github.com/chrischeng-c4/weave/issues/185), 2026-12-27). M1 to M7 stay.

It was tried on `macos-26` (image 20261215.0569.1, macOS 26.7.3, Xcode 26.6, the `safaridriver` of Safari 27.2) with an iPhone 17 Pro of iOS 26.5, and for the taps and the text also of iOS 26.2. The scripts were for this trial only and are not on `main`. The last one, of the 20 rounds, is in [commit `b8cf687`](https://github.com/chrischeng-c4/weave/commit/b8cf687), and the earlier ones are in the commits before it.

What works:

- A session with `platformName: iOS`, `safari:useSimulator` and `safari:deviceUDID`, for a simulator that `xcrun simctl boot` started. No setting of remote automation was needed. A session also started when the script had not opened Simulator.app, although the first tries of the first run failed like that. The 20 rounds ran with Simulator.app open. The boot took 72 to 135 seconds.
- The pages of the test server on `127.0.0.1` and on `localhost`, two callbacks of `requestAnimationFrame`, and `document.hasFocus()`.
- As on macOS, a `Secure` cookie is not kept on plain HTTP.

What is different from Safari on macOS, measured in runs [52112014230](https://github.com/chrischeng-c4/weave/actions/runs/52112014230), [52123562224](https://github.com/chrischeng-c4/weave/actions/runs/52123562224) and [52125069051](https://github.com/chrischeng-c4/weave/actions/runs/52125069051):

- **A tap does not end by itself.** After a click the finger stays down, and the page gets no `click`. "Release actions" (`DELETE /session/{id}/actions`) after each click ends it. Other forms of the actions did not.
- **Keys write no text.** Key actions and `element/value` give `keydown` and `keyup`, and the value of the field stays empty, also after a tap gave it the focus. `Enter` sends a form. `document.execCommand('insertText')` in a script writes text. So no test could type there. With the hardware keyboard of the simulator off, no session started, so that is not measured.
- **A file can be chosen.** The page can read a file of the host that `element/value` chose ([first run](https://github.com/chrischeng-c4/weave/actions/runs/52110298558)).

The results of the suite:

| Change of the client, on the runner only | Result |
|---|---|
| The capabilities of iOS and a longer limit for a new session | [3 of 16 tests passed](https://github.com/chrischeng-c4/weave/actions/runs/52110298558) |
| Also release actions after a click | [14 of 16 passed, once](https://github.com/chrischeng-c4/weave/actions/runs/52125069051). The other two need typed text. |
| Also text through `execCommand` | [20 rounds](https://github.com/chrischeng-c4/weave/actions/runs/52126736064): 17 passed and 3 failed, 316 of 320 test runs passed |

The 20 rounds were five jobs at the same time, each with one boot and then four rounds. No test, session of a test or round was tried again. Only the preparation after the boot tried the first session until one started.

Why it is not a job:

- Two of the four failures: `POST /session/{id}/url` got no answer within 20 seconds.
- The other two: a tap on a link to another site did not change the page within 10 seconds. The log cannot tell a lost tap from a slow load.
- A test is never run a second time (decision 24), so a job like this would fail often, and a failure would not show a defect of Weave.

All four failures were in the first round after a boot: three of the five first rounds failed. A first round took 229 to 388 seconds. The 15 later rounds passed, in 107 to 192 seconds. A job would run only a first round. Also, in two of the five jobs the first session after the boot timed out while it connected to Safari.

**To try again,** 20 of 20 rounds have to pass, with no test run a second time. A new runner image might help, and one in which a tap ends and keys write text would also remove two special paths of the client. A longer limit, or a first round that only warms up the simulator, might help too. None of this was measured.

## Manual steps on a phone

Write down for each step: the date, the device, the version of the system and the browser, the version of Weave, and what you saw. "Pass" needs each point.

**Before you start**

- Build a release: `weave build --release --manifest-path examples/qualify/Cargo.toml`, then start the server with the command that it prints. In this repository, `cargo run -p weave-cli --` runs `weave`. `/`, the start page, has a link to each page.
- Android: connect the phone with USB debugging, run `adb reverse tcp:3000 tcp:3000`, and open `http://localhost:3000` in Chrome. `localhost` counts as secure, so cookies and the installation work without a certificate.
- iPhone: open the app on an HTTPS address. An address such as `http://192.168.x.y:3000` is not enough: it is not secure, so the browser drops the `Secure` cookie. Where this address comes from is open ([decision 5 of the maintainer](#decisions-of-the-maintainer)).

**M1. Cookie.** On a Mac, Safari needs HTTPS too, until a normal window on `localhost` is checked. Open `/cookies`. Tap "Sign in". The page shows the name. Load the page again: the name is still there. Close the tab, open the page in a new tab: the name is still there. Tap a link to `/cookies` in another app, for example in a mail or a note: the name is there. Tap "Sign out", load again: no name.

**M2. Hydration and styles.** Open `/list`. The text "ready" appears. Tap "Add": one row appears. The coloured box is green. A red box means that the policy blocked the style.

**M3. Stream and "back".**
1. Open `/stream`. The number goes up each second.
2. Tap the link "Other page", wait 5 seconds, go back with the gesture of the system. In 5 seconds the number goes up again. Write down the text "kept" or "loaded again".
3. Go to the home screen for 60 seconds, then open the browser again. In 10 seconds the number goes up.
4. Cut the connection for 10 seconds. iPhone: airplane mode on, then off. Android: stop the server, then start it again, because airplane mode does not cut the USB connection. In 15 seconds the number goes up.

**M4. Input method.** Use a Zhuyin or Pinyin keyboard, then a Japanese one.
1. Open `/list`, tap the field of the third row and start a word. Do not choose a candidate.
2. The list changes its order each 2 seconds. The keyboard stays open, and the underlined text stays.
3. Choose the candidate. The field has the word once, not twice, and it keeps the focus.
4. Start another word and press Enter to choose it. The counter "Enter outside a composition" counts only a `keydown` of Enter with `isComposing` false and a `keyCode` that is not 229. 0 is right. Both conditions are needed: with the old order of WebKit, the Enter that ends a composition comes after `compositionend`, so `isComposing` is false, and only the `keyCode` 229 shows it. Write down the number.
On a Mac, do the same in Safari with the input method of the system.

**M5. Forms.** Open `/form`. Write down the text "loaded at …". Send the form empty: the error appears, the focus is on the field with the error, and "loaded at …" is the same. Fill it and send: the message appears once, and "loaded at …" is the same. Open `/upload`, choose a photo from the library and send: the page shows its name and size. On a Mac, turn JavaScript off in Safari and do both again: each answer is a full page. The line under "Start page" then says "loaded at: no script ran", and the focus does not move to the field with the error: the script of Weave does that.

**M6. New version.** Start the server with `QUALIFY_VERSION=1` in its environment. The app gives this text to `Version::new`. Without it, a new start of the same build has the same version. Open `/version`. Keep it open for a few seconds. Stop the server and start it again with `QUALIFY_VERSION=2`. Go to the home screen for 90 seconds, come back, and keep the page open. The text "A new version is there" appears after 60 to 90 seconds: Weave asks when the page is shown again and the last question is 60 seconds old, and it wants three equal answers, 30 seconds apart. If the browser loaded the page again, it has the new version already and there is no text: write that down and do the step again with the next number. Tap "Reload": the text is gone.

**M7. Home screen.**
- iPhone: in Safari, Share, "Add to Home Screen". The name and the icon are those of the app, and the icon has no black or white frame. Open it: there is no address bar. Sign in on `/cookies` inside it, close the app in the app switcher, open it again and open "Cookies": the name is there. Sign out: no name.
- Android: Chrome menu, "Install app" or "Add to home screen". Chrome shows the installation with the name of the app, not only a shortcut. The icon fills its shape, and nothing important is cut off. Open it: there is no address bar, and the top bar has the theme color. Sign in on `/cookies` inside it, close the app in the app switcher, open it again and open "Cookies": the name is there. Sign out: no name.
- Mac: Safari, File, "Add to Dock". The name and the icon are right.

## Costs

| Part | Cost |
|---|---|
| Firefox client | Estimate: 600 to 900 lines of Rust with the mock tests. The CDP client has about 1,500 lines without its tests in `tests/`. |
| Safari client | Estimate: 300 to 400 lines, because it does less |
| CI for a pull request | One more Linux job of about 27 minutes, in parallel |
| CI for `main` | One macOS job. Estimate: 10 to 15 minutes, most of it the build. Standard runners are free for public repositories. In a private repository a macOS minute costs about 10 times a Linux minute. |
| Upkeep | Two more browsers whose version changes with the runner image |

The Safari client cannot be tried in Safari on a developer machine under rule 4. Its mock test runs anywhere: its core takes the address of a driver.

## What this does not show

- A pass in the suite is not a pass of all tests in Safari.
- A WebDriver session of Safari is apart from the settings and the history of the user. A cookie after a restart of the browser and the normal profile are not covered.
- Old versions. Only the versions of the runner image are tested.
- Windows, other browsers on iOS, Samsung Internet, and WebViews in other apps.
- Speed and memory on a phone.

## Decisions of the maintainer

On 2026-12-23 the maintainer accepted the proposals.

1. **Firefox gets an own BiDi client in Rust.** It adds no dependency and no Node or Python.
2. **The Firefox tests may use the privileged scope of Firefox,** for the three things of decision 6: the focus, JavaScript off and the composition. The typed text came later, with [issue 180](https://github.com/chrischeng-c4/weave/issues/180), and the requests that were stopped with [issue 181](https://github.com/chrischeng-c4/weave/issues/181). Without it, JavaScript off needs a new browser start, and the composition and the focus are not tested.
3. **CI uses a macOS runner for Safari,** only on `main` and by hand, and not as a required check.
4. **The Firefox job blocks a merge after two weeks of stable runs.** The decision assumed about 4 minutes more of waiting for a pull request. It was 11 minutes on 2026-12-25, so decide this again before the job joins `gate`.
5. **The maintainer has an iPhone and an Android phone for the manual steps.** The app needs a host with HTTPS for the time of the check. Which one is open, and the automatic part does not wait for it.
6. **The WebKit build of Playwright is not used now.** Look at it again if the macOS job finds defects that are slow to fix without a local run.
7. **The checks get an example app of their own, `examples/qualify`.** `guide` shows how to write an app, and Lighthouse measures its pages.

## The sub-issues

Each one follows the order of `AGENTS.md`: tests first. 1 to 5 are in order. 6 needs 5. 7 needs 6. 8 needs 4 and 6. 9 needs 4 and two weeks of runs.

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
- [ ] The marker `needs Chromium or Firefox` and `check-browser.py --browser firefox` exist, and the job `test: browser (firefox)` runs the tests of this crate that have the marker. The job is not in `gate`. The script also knows `needs any browser`.
- [ ] `AGENTS.md`, `CONTRIBUTING.md`, `docs/architecture.md`, `docs/operations/README.md`, ADR 0009 and the documentation of the crate describe the three markers. The table of variables has `WEAVE_BROWSER` and `WEAVE_FIREFOX`.
- [ ] A test of the script shows that it fails for a test that did not run, for an unknown marker, and for no tests.

### 3. `feat: requests, violations, scripts off and compositions in Firefox`

- [ ] `on_post`, `on_path` and `release_requests` hold, fail and answer a request. A held request reaches the server only after the release.
- [ ] `requests` has the method, the URL, the headers, the body and the kind. A page load has the kind `Document`, a `fetch` of a script does not.
- [ ] `cancelled` has a request that the page aborted, also while the test holds it, and a closed `EventSource`. It does not have one that the test failed, or one that ended because the page was left.
- [ ] `violations` has the form of decision 7 for a blocked script, style attribute and image, and for the directives without `-src`. An entry that cannot be read is there in full.
- [ ] `console` has the messages of the console, the uncaught errors and the errors of the browser, in the form of today: `<level>: <text>`. A page without a problem has none.
- [ ] `status` is the status of the last page, also for 404 and after a redirect.
- [ ] After `disable_javascript` no script of the page runs, and `eval` still works.
- [ ] `compose` and `insert_text` give trusted composition events and the final text.
- [ ] `app_manifest` and `installability_errors` panic with a clear text.

### 4. `test: run the browser tests in Firefox in CI`

- [ ] Each browser test of the workspace has a marker of decision 8. Each test with `needs Chromium` has a reason beside it.
- [ ] The job `test: browser (firefox)` passes. The log shows the version of Firefox and the number of tests.
- [ ] Each defect of Weave has a regression test and a fix, or its own issue.
- [ ] The tests of ADR 0019 still require a kept page in Chromium. In Firefox, a test with an open stream requires the page that loads again, and a test with a closed stream requires a kept page.
- [ ] The time of the job is in the pull request.

### 5. `test: a qualification app and suite for every browser`

- [x] `examples/qualify` has the pages `/cookies`, `/list`, `/stream`, `/form`, `/upload` and `/version`, a manifest and its icons, and the texts that M1 to M7 name.
- [x] The suite has a test for each row of the matrix that says "suite", and passes in Chromium and Firefox.
- [x] `/upload` takes a photo of a phone: `App::body_limit` is 20 MiB there. A test sends a file of 10 MiB.
- [x] `/form` and `/upload` show "loaded at …", set when the page loads. `/list` has the counter of M4. A test outside the suite, with the marker `needs Chromium or Firefox`, sends an Enter inside and outside a composition.
- [x] `QUALIFY_VERSION` sets the version of the app. A test starts the app with two values and gets two versions.
- [x] A post from the other host arrives without the session cookie, and a link from it arrives with the cookie.
- [x] The tests of the suite have the marker `needs any browser`, and `check-browser.py` runs them for `chromium` and `firefox`.
- [x] The suite uses only the functions of decision 12. A driver in test mode that has only these runs it.
- [x] `TestServer` records requests, holds and refuses a request to a path, cuts an open answer, gives a `localhost` URL, and collects reports of the policy. Each has a test.
- [x] After a real "back", the stream is open again. The test asserts the known result of each browser (decision 11).

### 6. `feat: Safari in CI through safaridriver`

- [x] First, a run on the runner says in the issue: is remote automation on, does a session with `webSocketUrl` give a BiDi socket, and can `safaridriver` choose a file. If BiDi works, the ADR is changed before the client is written.
- [x] A client of classic WebDriver passes a mock test: a new session, an error answer, a time limit, and the end of the session when a test panics.
- [x] `WEAVE_BROWSER=safari` panics when `CI` is not set, before a program starts. A test shows it.
- [x] `check-browser.py --browser safari` runs exactly the tests with `needs any browser`.
- [ ] The suite runs on `macos-26` on a push to `main` and by hand, one test at a time. The log shows the version of Safari.
- [x] Each defect of Weave has a fix with a regression test, or its own issue.

### 7. `test: try the suite in the iOS simulator`

- [x] The pull request says whether `safaridriver` can start a session in the simulator of the runner, with the log.
- [x] If it can and the suite passes there reliably: the suite runs there on `main`. If not: the matrix says so with the reason, and nothing else changes.

### 8. `docs: the browser matrix and its first record`

- [ ] `docs/operations/browsers.md` has the matrix, the steps M1 to M7 and a table of records: date, browser, version, system, version of Weave, result.
- [ ] Firefox and Safari have a record from CI, with a link to the run.
- [ ] iOS Safari and Android Chrome have a record, or the word "pending" with the steps.
- [ ] The texts about Firefox and Safari in `README.md`, ADR 0009, ADR 0020 and the operations document say what is now known. The notes of old versions stay as they are.

### 9. `ci: the Firefox job blocks a merge`

- [ ] The issue lists the runs of two weeks, and each failure has a cause in the code.
- [ ] `gate` needs the job, and a pull request with a failing Firefox test cannot merge.

## Sources

Read on 2026-12-22, and the bugs about the input method on 2026-12-23.

- Runner images: [Ubuntu 24.04](https://github.com/actions/runner-images/blob/main/images/ubuntu/Ubuntu2404-Readme.md) (Firefox 161.0), [macOS 26](https://github.com/actions/runner-images/blob/main/images/macos/macos-26-arm64-Readme.md) (Safari and SafariDriver 27.2).
- Firefox: the [BiDi modules](https://github.com/mozilla-firefox/firefox/tree/main/remote/webdriver-bidi/modules/root) in its source.
- Safari: [About WebDriver for Safari](https://developer.apple.com/documentation/webkit/about-webdriver-for-safari) (one session at a time), the manual page `safaridriver(1)`, and the [release notes of Safari 27](https://developer.apple.com/documentation/safari-release-notes/safari-27-release-notes) ("Added support for secure cookies on loopback hosts").
- WebKit: the [BiDi protocol files](https://github.com/WebKit/WebKit/tree/main/Source/WebKit/UIProcess/Automation/protocol), `ENABLE_WEBDRIVER_BIDI` in [OptionsGTK.cmake](https://github.com/WebKit/WebKit/blob/main/Source/cmake/OptionsGTK.cmake), [PlatformEnableCocoa.h](https://github.com/WebKit/WebKit/blob/main/Source/WTF/wtf/PlatformEnableCocoa.h), and [bug 281149](https://bugs.webkit.org/show_bug.cgi?id=281149) about `localhost`.
- [WebKitGTK MiniBrowser in web-platform-tests](https://web-platform-tests.org/running-tests/webkitgtk_minibrowser.html): no headless mode.
- Playwright: [browsers](https://playwright.dev/docs/browsers#webkit), and its [WebKit code](https://github.com/microsoft/playwright/tree/main/packages/playwright-core/src/server/webkit).
- GitHub: [prices of the runners](https://docs.github.com/en/billing/reference/actions-runner-pricing) and [free use](https://docs.github.com/en/billing/concepts/product-billing/github-actions).
