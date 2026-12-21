# ADR 0027: a Lighthouse check of the example pages

Status: accepted (2026-12-21, [issue 117](https://github.com/chrischeng-c4/weave/issues/117))

## Context

Nothing measured the pages of Weave the way a browser audit does. A change could make a page larger, or break a point of accessibility or SEO, without a failing check.

[Lighthouse](https://github.com/GoogleChrome/lighthouse) measures the page that the browser gets. That is the output of Weave, the components of Surface and the content together. The example pages have fixed content, which keeps the effect of the content small.

## Decisions

### The tool

1. The official Lighthouse CLI, from npm, at one exact version. `scripts/lighthouse/package-lock.json` fixes its dependencies too. It is a tool for tests only. No crate and no app depends on it.
2. Lighthouse runs only on Node, and the repository had no Node toolchain ([ADR 0009](0009-browser-tests.md)). Node is used for this one tool. The script around it, `scripts/check-lighthouse.py`, is Python, like the other scripts of the repository. It builds, starts the servers and reads the reports. It needs only the standard library, so the job does not compile one more Rust program.
3. The command, the flags and the JSON fields that the script reads are in one block at the start of `scripts/check-lighthouse.py`. A Lighthouse in another language replaces that block.
4. The browser is headless and has a temporary profile. The script uses `WEAVE_CHROMIUM` when it is set, as the browser tests do.

### What is measured

5. A release build (`weave build --release --wasm-opt require`), never `weave dev`.
6. Three targets: `guide` from its server, `guide` as a static site from a plain file server, and `surface-showcase` from its server.
7. `scripts/lighthouse/limits.json` lists the pages and their limits. Pages that are not in the list:

| Page | Why not |
|---|---|
| `/old` | A redirect. Lighthouse would measure the target page. |
| `/fail`, the 404 page | Their status is 500 and 404. Lighthouse does not audit such a page. |
| `/progress` | Its island holds an event stream open, so the load does not end. |

8. Lighthouse runs with its default settings: a phone screen and a simulated slow network.

### Limits

9. Accessibility, SEO and best practices have a lowest score for each page. The performance score is recorded and has no limit, because it depends on the speed of the machine.
10. The JavaScript, the WebAssembly and the CSS of each page have a highest size. The size is that of the content before compression (`resourceSize`), so it does not change with the server or the network. An inline script or style is part of the HTML and is not counted.
11. The limits come from a measurement, repeated to see whether the values change:
    - a score limit is the lowest score of the runs;
    - a size limit is the largest size of the runs plus 10 %, rounded up to a whole KiB. The margin covers the difference between machines: a WebAssembly file holds some paths of the machine that built it;
    - a size of 0 stays 0. A page without a script that gets one fails.
12. `--update-limits` writes the limits from a new measurement. A change of `limits.json` is reviewed like any change. A limit that becomes weaker needs its reason in the pull request.

### When a page cannot be measured

A page fails, and is not measured in part, when it redirects, when a request does not arrive (except `/favicon.ico`), when the report cannot be read, or when Lighthouse does not end in time. In the last case the script stops the browser and removes its temporary profile. The other pages are still measured.

### CI

13. The job `check: lighthouse` runs the check and writes a table into the job summary. The reports are an artifact. The job `gate` does not need it, so it does not block a merge. The maintainer decides later whether it becomes a required check.

## What the check does not show

- **The quality of the content.** A page with wrong or useless text can have every point.
- **The rank in a search engine.** The SEO category checks that a page can be read and indexed.
- **A complete check of accessibility.** Lighthouse checks a part of the rules that a program can check. It does not use the page with a keyboard or a screen reader.
- **The speed for real users.** It is one simulated phone on the machine of the check.
- **Other states of a page.** It loads each page once. It does not open a menu, send a form or change the theme. It checks the light theme only.
- **A rise within the margin.** A size can grow by 10 % and the round-up to a whole KiB before the check fails. For content below 1 KiB that is several times its size: 181 bytes of CSS have a limit of 1024.

## Consequences

- The job needs Node and downloads Lighthouse from npm.
- A new version of Chrome on the runner image can change a score without a change in the repository.
- A new example page is not measured until it is in `limits.json`.

The commands and the first results are in [operations/lighthouse.md](../operations/lighthouse.md).
