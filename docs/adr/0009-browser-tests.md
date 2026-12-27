# 9. Browser tests drive Chromium through the DevTools protocol

Date: 2026-12-13

## Status

Accepted

## Context

A part of Weave works only in a browser: forms, scripts, the content security policy and islands. CI compiled that part and did not run it. The form that updates a part of the page ([#23](https://github.com/chrischeng-c4/weave/issues/23)) has criteria that only a browser can check. Its tests must turn JavaScript off, read the console and the violations of the policy, count and hold requests, and make a request fail.

The owner decided on 2026-12-13 that CI gets a browser test, in Chromium only. The repository has no Node toolchain.

## Decision

The crate `weave-browser-test` is a small client of the DevTools protocol on `tokio-tungstenite`. It is a development dependency and it is not published.

| Option | Why not |
|---|---|
| Playwright | It needs a Node toolchain and downloads its own browsers. |
| `fantoccini`, `thirtyfour` (WebDriver) | They need a `chromedriver` of the same version as the browser. Classic WebDriver cannot hold a request or make it fail. |
| `chromiumoxide` | It does what we need, but it brings about 100 more crates, most of them for a protocol that we use little of. |
| `headless_chrome` | About 80 more crates. It decides about a request in a synchronous callback, so holding a request is awkward. |

The own client brings about 20 crates, and most of them are in the build already.

A test that needs Chromium has `#[ignore = "needs Chromium"]`. Since [ADR 0029](0029-browser-qualification.md) two more markers name the tests that other browsers can run too: `needs Chromium or Firefox` and `needs any browser`. `cargo test` then passes on a machine without a browser and shows these tests as ignored. CI runs them with `--include-ignored`, and there a missing browser is a failure.

The browser is the one that `WEAVE_CHROMIUM` names, else an installed Chromium or Google Chrome. Each browser has a new, empty profile. CI takes the Google Chrome of the `ubuntu-24.04` runner image and downloads none.

## Consequences

- The client is our code. A new need can mean a new DevTools command in it.
- The version of the browser in CI changes with the runner image. A test can fail without a change in the repository. The log of the job shows the version.
- `cargo test --workspace` on a developer machine does not run the browser tests. Run them by hand after a change to a page or to the client.
- Firefox runs the tests since [issue 180](https://github.com/chrischeng-c4/weave/issues/180) and [issue 182](https://github.com/chrischeng-c4/weave/issues/182), except those that need a function of Chromium and those of a large defect with its own issue. Safari runs only the suite of `examples/qualify` in CI ([ADR 0029](0029-browser-qualification.md)).
