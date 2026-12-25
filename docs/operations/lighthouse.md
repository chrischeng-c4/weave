# The Lighthouse check

It measures the pages of the example apps the way a browser audit does. [ADR 0027](../adr/0027-lighthouse-check.md) says what is measured, how the limits are set and what the check does not show.

## Run it

It needs Node 22.19 or newer with npm, Google Chrome or Chromium, `wasm-opt` of binaryen in `PATH`, and the target `wasm32-unknown-unknown`.

```bash
CARGO_TARGET_DIR=/tmp/cargo-target/weave python3 scripts/check-lighthouse.py
```

It builds `guide` and `surface-showcase` for release, installs Lighthouse of `scripts/lighthouse/package-lock.json` below the work folder, and measures each page of `scripts/lighthouse/limits.json`. It exits with 1 when a page breaks a limit or cannot be measured. A page cannot be measured when it redirects, or when a file that it asks for does not arrive: a status of 400 or more, or -1 when the network lost the request (except `/favicon.ico`). A server that does not start fails its pages, and the other targets are still measured. The browser is headless with a temporary profile. Set `WEAVE_CHROMIUM` to use another program.

| Option | What it does |
|---|---|
| `--runs N` | Measures each page N times. The worst run counts, and the table shows the range. |
| `--update-limits` | Writes new limits from this measurement, when every page could be measured. Use it with `--runs 5`. |
| `--skip-build` | Uses the programs and the static site of the last run. It needs the `--work-dir` of that run. |
| `--work-dir DIR` | The folder for Lighthouse, the static site and the reports. The default is a new private folder in the temporary folder of the system. The script prints its path. |

The reports are in `<work folder>/reports`: one JSON file for each run, and `results.json`. In CI they are the artifact `lighthouse-reports` of the job `check: lighthouse`, and the table is in the summary of the job.

The tests of the script need no browser: `python3 scripts/test_check_lighthouse.py`.

## The interface to Lighthouse

This is all that the script uses. It is one block in `scripts/check-lighthouse.py`.

| Part | Value |
|---|---|
| Version | `lighthouse` 13.9.1 from npm |
| Install | `npm ci --no-audit --no-fund --ignore-scripts` |
| Command | `node_modules/.bin/lighthouse <url>` |
| Flags | `--output=json`, `--output-path=<file>`, `--only-categories=performance,accessibility,best-practices,seo`, `--chrome-flags=--headless=new`, `--no-enable-error-reporting`, `--quiet` |
| Browser | the variable `CHROME_PATH` |
| Failed run | `runtimeError.code`, `runtimeError.message` |
| Redirect | `requestedUrl`, `finalDisplayedUrl` |
| Scores | `categories.<id>.score`, from 0 to 1 |
| Failed audits | `categories.<id>.auditRefs[].id` and `.weight`, `audits.<id>.score` |
| Sizes | `audits["network-requests"].details.items[]`: `url`, `mimeType`, `resourceType`, `resourceSize`, `statusCode` |

## The first results

Measured on 2026-12-21 on a Mac (Apple silicon), with Lighthouse 13.9.1 and Chrome 159, five runs of each page. Other work ran on the machine, with a load of about 10.

**No value changed between the five runs,** neither a score nor a size. The limits are therefore the measured scores, and the measured sizes plus 10 %, rounded up to a whole KiB. This does not show that the values stay the same on another machine or with another Chrome.

One run in CI on the same day (Ubuntu 24.04, Chrome 158) gave the same three scores for every page. The sizes of CSS were the same. JavaScript differed by 3 bytes on one page and WebAssembly by less than 80 bytes. **The performance score did differ:** 98 for `guide` `/` and 86 for `/console`, where the Mac had 100. This is why it has no limit.

The tables are the Mac values.

`guide` from its server (S) and as a static site (F). The two have the same values for each page that both have. On the Mac, performance is 100 on every page of the three targets.

| Page | In | Accessibility | Best practices | SEO | JS bytes | Wasm bytes | CSS bytes |
|---|---|---|---|---|---|---|---|
| `/` | S F | 100 | 96 | 100 | 0 | 0 | 181 |
| `/docs` | S F | 90 | 96 | 100 | 0 | 0 | 181 |
| `/docs/intro` | S F | 90 | 96 | 92 | 0 | 0 | 181 |
| `/docs/routing/catch-all` | S F | 90 | 96 | 92 | 0 | 0 | 181 |
| `/search?q=layout` | S | 100 | 96 | 54 | 34041 | 320294 | 181 |
| `/account` | S | 100 | 96 | 91 | 0 | 0 | 181 |
| `/canvas` | S F | 100 | 96 | 91 | 34041 | 320294 | 181 |
| `/controls` | S F | 86 | 96 | 91 | 34041 | 320294 | 181 |
| `/slow` | S F | 100 | 96 | 91 | 0 | 0 | 181 |

`surface-showcase`:

| Page | Accessibility | Best practices | SEO | JS bytes | Wasm bytes | CSS bytes |
|---|---|---|---|---|---|---|
| `/` | 100 | 100 | 90 | 0 | 0 | 220370 |
| `/console` | 100 | 100 | 90 | 139739 | 341166 | 220370 |
| `/feedback` | 100 | 100 | 90 | 0 | 0 | 220370 |

### Surface v0.16.0

The files of Surface v0.16.0 are larger, so the check failed. The maintainer decided on 2026-12-22 to raise two limits of `surface-showcase` for the release v0.16.0. They come from the sizes that CI measured, plus 10 %, rounded up to a whole KiB. The scores and the other limits did not change.

| Size | Pages | Surface v0.1.139 | Surface v0.16.0 | Limit before | Limit now |
|---|---|---|---|---|---|
| CSS bytes | all three | 220370 | 255716 | 242688 | 281600 |
| JS bytes | `/console` | 139739 | 200053 | 154624 | 220160 |

### Surface v0.18.0

Surface v0.18.0 has small copies of its two files, without comments and indentation, and `weave-surface` serves them. So the two limits go down again, by the same rule. The CSS limit is the one from before v0.16.0.

| Size | Pages | Surface v0.17.0, full files | Surface v0.18.0, small files | Limit before | Limit now |
|---|---|---|---|---|---|
| CSS bytes | all three | 262846 | 220172 | 281600 | 242688 |
| JS bytes | `/console` | 215561 | 163239 | 220160 | 180224 |

### A small browser file (issue 224)

Since [issue 224](https://github.com/chrischeng-c4/weave/issues/224), `weave build --release` builds the browser half for size ([ADR 0035](../adr/0035-wasm-size-and-splitting.md#the-size-settings-of-weave-build---release-issue-224)). CI measured these sizes of WebAssembly on 2026-12-25, one run of each page. The limits did not change.

| Pages | Before | After | Limit |
|---|---|---|---|
| `surface-showcase` `/console` | 370878 | 247345 (-33%) | 375808 |
| `guide`, each page with an island | 317504 | 199738 (-37%) | 353280 |

The performance score of `/console` was 95 in that run. It has no limit, and runs of `main` gave 85 to 100.

### Weave v0.23.0 and Surface v0.23.0 (issue 244)

The limits of the new sizes go down, so that the gain of the small browser file and of the icons of Surface stays. CI measured these sizes on 2026-12-25, one run of each page, with Surface at `43cac214`, a candidate for v0.23.0. The tag v0.23.0 has the same code: it differs in the version, in the first line of two style sheets and in docs. At the tag, CI measured 207176 bytes of WebAssembly for `/console`, 555 more, and the other sizes of the table were the same. The cause of the difference was not examined. The limit of 227328 stays: it leaves 9.7 %. The rule is the one of `--update-limits`: the size plus 10 %, rounded up to a whole KiB. No limit went up.

| Size | Pages | Measured | Limit before | Limit now |
|---|---|---|---|---|
| Wasm bytes | `surface-showcase` `/console` | 206621 | 375808 | 227328 (222 KiB) |
| JS bytes | `surface-showcase` `/console` | 147018 | 180224 | 161792 (158 KiB) |
| Wasm bytes | `guide`, each page with an island | 199738 | 353280 | 220160 (215 KiB) |

The other limits of size did not change. By the rule, the CSS of `surface-showcase` (225513 bytes) would get 248832, which is more than the limit of 242688. The JavaScript of `guide` (34128 bytes) gets the limit that it has.

### Where the lost points come from

None of the failed audits comes from the HTML that Weave writes by itself. The limits accept the present state. When one of these is fixed, raise the limit.

| Audit | Pages | Belongs to | Cause |
|---|---|---|---|
| `errors-in-console` (best practices) | all of `guide` | the example | The app has no `favicon.ico` and no `<link rel="icon">`, so the browser gets a 404. |
| `target-size` (accessibility) | `/docs…` | the example | The two links of the side menu are too close. |
| `label`, `select-name` (accessibility) | `/controls` | the example | The `<textarea>` and the `<select>` have no label. |
| `canonical` (SEO) | `/docs/intro`, `/docs/routing/catch-all` | the example | The route writes a relative canonical link in `<Head>`. `Metadata::canonical` makes it absolute. |
| `meta-description` (SEO) | several of `guide`, all of `surface-showcase` | the example | The pages set no description. |
| `is-crawlable` (SEO) | `/search` | the example, on purpose | `robots.txt` of the app forbids the page. |

### Sizes

- **Weave.** A page without an island has no JavaScript and no WebAssembly. In the first results, the first island brought about 34 KB of JavaScript and 320 KB of WebAssembly, about 130 KB together as transferred by the server of the app. Since issue 224 it is about 34 KB of JavaScript and 200 KB of WebAssembly ([A small browser file](#a-small-browser-file-issue-224)).
- **Surface.** With Surface v0.1.139, every page of the showcase loaded one stylesheet of 220 KB (29 KB transferred), also the pages that use a few components. `/console` also loaded 109 KB of JavaScript of the Surface web components. Lighthouse gave these pages a performance of 100, so this is a fact about the size, not a failed audit.
- **Not counted.** Inline scripts and inline styles are part of the HTML and are not in any size. The styles of a component of the app are inline. The HTML of `/console` is 100 KB.

### Two things that Weave could do

They are not faults, and this work changes no crate:

- `WebApp` writes the Apple icon and the manifest, and no `<link rel="icon">`. An app with `WebApp` icons and no `favicon.ico` still gets the 404.
- A relative canonical link in `<Head>` stays relative. `Metadata::canonical` is the way that uses the URL of the site.
