# Operations

## Build and run an app

```bash
weave build --manifest-path path/to/app/Cargo.toml
weave dev --manifest-path path/to/app/Cargo.toml
```

`weave dev` builds the app, then runs the server with `WEAVE_PKG_DIR` set to the package folder and `WEAVE_PUBLIC_DIR` set to the `public` folder of the app.
It watches the files of the app. After a change it builds again and starts the server again, and the browser loads the page again.

- `--watch <path>` adds a file or a folder to the watch. You can give it more than one time.
- `--no-watch` builds and runs one time.
- A `public` folder that you make while `weave dev` runs is not watched. Start `weave dev` again.
- If you stop `weave dev` with a signal other than the interrupt of the terminal, the server process can stay. Stop it yourself.

In production, start the server binary yourself. Set `WEAVE_PKG_DIR` and `WEAVE_PUBLIC_DIR`, and do not set `WEAVE_DEV_BUILD` or `WEAVE_STATIC_DIR`. Deploy the whole package folder.

The server reads the manifest of the package folder when it starts. After a new `weave build`, start the server again. Two builds into the folder of a running server remove the files that it uses: deploy into a new folder, or start the server after each build.

Two builds of one app in the same target folder wait for each other.

## Names of an app

`weave build` takes its names from `Cargo.toml`. Three names can differ:

- The **package name** (`[package] name`) names the browser package: `<package>.js` and `<package>_bg.wasm`, with each `-` written as `_`. The folder is `target/weave/<package name>/pkg`. The URLs below `/_weave/` use these names.
- The **library name** (`[lib] name`) can be another name. Cargo writes the WebAssembly file of the library under it, and `weave build` reads that file. Without `[lib] name`, the library has the package name with `_`.
- The **server program** is a binary of the package: the one named like the package, or the only one. Its name can differ from the package name, for example with `[[bin]]`. With several binaries and none named like the package, `weave build` cannot tell which is the server: it prints the path of the package name, as before.

```toml
[package]
name = "my-app"

[lib]
name = "shop"                  # Cargo writes shop.wasm
crate-type = ["cdylib", "rlib"]
```

The library must be a `cdylib`: `crate-type` has `"cdylib"` under `[lib]`. A release build (`weave build --release`) adds it for the browser build, so a library with only `"rlib"` builds in release. It does not add it when LTO is off: the `lto` of the release profile (in `Cargo.toml`, a Cargo config file or `CARGO_PROFILE_RELEASE_LTO`), or the rustflags `embed-bitcode=no` or `prefer-dynamic` ([ADR 0035](../adr/0035-wasm-size-and-splitting.md)). A debug build and `weave dev` stop before Cargo runs, and the message says which line to add.

## Static hosts

`weave build --release --static` writes the site into `<target-dir>/weave/<app>/site`, or into `--out <dir>`. Upload the content of that folder to the root of the host, also the hidden file `.nojekyll`. With `App::base_path`, serve the folder at that prefix. The rules are in [ADR 0021](../adr/0021-static-site-generation.md).

- The CLI replaces the whole output folder. It lists the files that it wrote in `.weave-static`. When the folder holds another file or folder, for example one that you added, the next build refuses and names it. Move it away: a file that the site needs belongs in `public/`.
- A build that was stopped while it replaced the folder can leave the old files in `.<name>.weave-staging-<number>` beside it. The next build puts them back.
- Each page has the time limit `App::timeout`. The export as a whole has no other limit. After the last file, `main` has 30 seconds to end (`WEAVE_STATIC_END_SECS`), or the CLI stops it and the build fails.
- In CI with a cache of `target/`, give `--out` a folder outside `target/`. A cache action such as `Swatinem/rust-cache` removes the files there and keeps the folders. The next build then finds a folder that is not empty and has no `.weave-static`, and refuses it. Delete that folder once, or use `--out`.
- `main` runs during the build. Set the variables that it needs, for example the URL of a content server.
- `404.html` must be the page of the host for a path without a file. GitHub Pages and many hosts use it by its name.

**What goes into `public/`.**

- A custom domain of GitHub Pages: put the file `CNAME` into `public/`. A file that you add to the output stops the next build.
- A name that starts with `.` is not copied, as on the server: also `.well-known/`. Add such files at the host, or in a step after the build.
- A symbolic link in `public/` is followed. Its target is published, also when it is outside the project.

**A site below a path,** for example a project site of GitHub Pages at `https://<user>.github.io/<repo>/`: call `app.base_path("/<repo>")`. Without it, the pages ask for `/_weave/…`, `/style.css` and other paths at the root of the host. They get 404: the islands do not start, and the links leave the site. A URL that your own view writes as text does not get the prefix: use `PageRequest::href`.

**The files of a page.** `about/index.html` works on every file server. Many hosts redirect `/about` to `/about/` for it, and the canonical URL of Weave has no `/` at the end. A host that serves `about.html` as `/about` needs `StaticSite::html_files()`, and then has no redirect.

**Headers.** A file cannot set a response header. Set these at the host:

| Header | Value of the server |
|---|---|
| `x-content-type-options` | `nosniff` |
| `referrer-policy` | `strict-origin-when-cross-origin` |
| `x-frame-options`, or `frame-ancestors` in a policy header | `SAMEORIGIN`, or `'self'` |
| `strict-transport-security` | only when the app calls `Security::hsts` |
| `cache-control` for `_weave/<hash>/` | `public, max-age=31536000, immutable` |
| `cache-control` for the hashed names of `public/`, for example `style.0123456789abcdef.css` | `public, max-age=31536000, immutable` |

- A policy in a `<meta>` cannot have `frame-ancestors`, `report-uri` or `sandbox`, and a report-only policy does not work there.
- A `noindex` of `Site::indexable(false)` reaches the pages as `<meta name="robots">`, but not the files of `public/`. To keep those out too, send `x-robots-tag: noindex` at the host.
- The host must send `.wasm` as `application/wasm`, or the islands do not start.
- A file that a page names with [`asset`](../adr/0022-hashed-static-files.md) is written twice: with its hashed name and with its plain name. Set the long `cache-control` only for names with a hash of 16 hex digits before the last extension, or at the end of a name without an extension. A host removes an old hashed file with each new upload, so an open page of the version before can lose a file. Keep the old files for a while when that matters.
- After `weave build --release`, the export copies the `.br` files beside the files of `_weave/<hash>/` ([ADR 0039](../adr/0039-brotli-files-at-build.md)). These names match what `brotli_static` of nginx and `precompressed` of Caddy look for. A host without such a setting ignores them.

## Sizes of the WebAssembly files

A baseline for [ADR 0017](../adr/0017-hashed-browser-package.md), measured on 2026-12-19 with Rust 1.99.1 and `wasm-opt` version 133. Both columns of an app are `weave build --release` of the same commit, with `--wasm-opt off` and `--wasm-opt require`. gzip and Brotli are the bytes that the server of the app sends with its own compression.

| File | Raw | gzip | Brotli |
|---|---|---|---|
| `todos`, not optimized | 192,531 | 54,773 | 52,235 |
| `todos`, `wasm-opt -Oz` | 113,963 (-41%) | 45,656 (-17%) | 44,281 (-15%) |
| `surface-showcase`, not optimized | 480,368 | 144,140 | 134,502 |
| `surface-showcase`, `wasm-opt -Oz` | 326,825 (-32%) | 128,694 (-11%) | 121,290 (-10%) |

`todos` has no island, so none of its pages loads its `.wasm` file: its two rows show only what `wasm-opt` does to a file. The file of `surface-showcase` is one that a page downloads.

Since [issue 224](https://github.com/chrischeng-c4/weave/issues/224), `weave build --release` also builds the browser half for size. Measured on 2026-12-25 with Rust 1.99.1 and `wasm-opt` version 133, both columns at the same commit; "before" is with the three keys set to the defaults of Cargo. gzip is `gzip -6` and Brotli is `brotli -q 6` of the file, the level of the server ([ADR 0036](../adr/0036-compress-static-files-once.md)).

| File | Raw: before | after | gzip: before | after | Brotli: before | after |
|---|---|---|---|---|---|---|
| `surface-showcase` | 371,092 | 247,680 (-33%) | 145,597 | 97,897 (-33%) | 129,997 | 89,719 (-31%) |
| `hello` | 266,929 | 162,083 (-39%) | 110,372 | 68,115 (-38%) | 97,935 | 62,546 (-36%) |

| `weave build --release`, two runs each | Clean: before | after | After a change of one island: before | after |
|---|---|---|---|---|
| `surface-showcase` | 34.4 s, 34.1 s | 36.6 s, 36.6 s | 3.6 s, 3.6 s | 5.3 s, 5.3 s |
| `hello` | 28.8 s, 28.0 s | 30.5 s, 30.3 s | 3.1 s, 3.0 s | 4.5 s, 4.5 s |

## Browser tests

The tests that drive a browser are ignored by `cargo test`. Run them with a Chromium or a Google Chrome that is installed on the machine. Some of them also need `wasm-opt` of [binaryen](https://github.com/WebAssembly/binaryen) in `PATH`, for example those of `surface-showcase` that load its browser package:

```bash
rustup target add wasm32-unknown-unknown
CARGO_TARGET_DIR=/tmp/cargo-target/weave python3 scripts/check-browser.py
```

The test program looks for `chromium` or `google-chrome` in `PATH`, then for the application on macOS. Set `WEAVE_CHROMIUM` to use another program. Each test starts its own browser with a new, empty profile. It does not use your profile. No browser is downloaded.

At most `WEAVE_BROWSER_LIMIT` tests on the computer have a browser at the same time, over all test programs. Without the variable it is a quarter of the cores, and at least 2. The others wait, and the wait is not part of their time limits. A browser ends with its test program, also after Ctrl-C, `timeout` or `kill -9`, and its profile is removed ([ADR 0034](../adr/0034-browser-limit-and-cleanup.md)).

To run the tests that also support Firefox in Firefox, with the same target and the same `wasm-opt`:

```bash
CARGO_TARGET_DIR=/tmp/cargo-target/weave python3 scripts/check-browser.py --browser firefox
```

The test program looks for `firefox` in `PATH`, then for the application on macOS. Set `WEAVE_FIREFOX` to use another program. Firefox gets a new home folder too, because it writes to the home folder even with a profile of its own. Its profile turns off what Firefox loads from Mozilla and others by itself. To run one test in Firefox, set `WEAVE_BROWSER=firefox` for `cargo test`.

A new test has the marker `needs Chromium or Firefox`. It has `needs Chromium` only when it needs a function that only Chromium has, and a comment above the marker names it, or when it shows a large defect with its own issue, which the comment names ([ADR 0029](../adr/0029-browser-qualification.md), decision 8).

| Marker | Chromium | Firefox | Safari |
|---|---|---|---|
| `#[ignore = "needs Chromium"]` | yes | no | no |
| `#[ignore = "needs Chromium or Firefox"]` | yes | yes | no |
| `#[ignore = "needs any browser"]` | yes | yes | yes |

A test with `needs any browser` opens its page with `Page::open_basic`, which has only what the driver of Safari has, and takes its server from `TestServer::watch`, which records the requests and the reports of the content security policy ([ADR 0029](../adr/0029-browser-qualification.md), decisions 12 and 13).

CI uses the same script in `test: browser`. It finds packages with
a marked test, runs their suites, and checks each marked test against the
results. An unknown marker is a failure. The job `test: browser (firefox)`
runs the script with `--browser firefox`. It does not block a merge yet. The hello
and Surface examples build their Wasm from the current checkout.

The job `test: browser (safari)`, in `.github/workflows/safari.yml`, runs the
script with `--browser safari` on `macos-26`, on a push to `main` and by hand.
It does not run on a pull request and does not block a merge. It runs the 16
tests of `examples/qualify`, one at a time. A pass says nothing about the other
tests, about Safari on an iPhone, or about a normal window of Safari.
Do not run Safari tests on your own machine: the driver starts only when `CI`
is set, because it opens a window.

One safaridriver serves a whole test program. A start of it, or of a session,
has failed on the runner now and then, and the cause is not known
([ADR 0029](../adr/0029-browser-qualification.md), "Known failure"). When this
job fails, read the message first. When a start failed, write the message and
the link of the run in an issue. `safaridriver stopped at start` has the exit
status in it. Do not only run the job again.

### Lighthouse

[The Lighthouse check](lighthouse.md) measures the example pages: scores for accessibility, SEO and best practices, and the size of the JavaScript, the WebAssembly and the CSS.

### Compact console

For [#37](https://github.com/chrischeng-c4/weave/issues/37), check the console
at 320, 390, 768 and 1280 CSS pixels before and after resizing the same tab.
Check both overlay scrollbars and scrollbars that reserve space.
Compare the document's scroll width and the main region's right edge with
`document.documentElement.clientWidth`. The window's `innerWidth` also
includes the space taken by a vertical scrollbar.

The app bar actions and the snackbar must fit the space left by the
scrollbar. A table or a tab strip can scroll inside its own bounds.
The document itself must have no horizontal overflow. The drawer,
navigation links and the current form state must survive resizing.

## The key of the sessions

An app with [sessions](../adr/0020-sessions-and-signed-cookies.md) needs a secret key of at least 32 bytes, as base64. Make one:

```bash
openssl rand -base64 32
```

- Give it to the server in an environment variable, for example `APP_KEY`, from the secret store of the platform. Do not put it in the repository, in an image or in a log.
- Each server of one app has the same key. Each app and each environment has its own key.
- Whoever has the key can sign in as any user.

**To change the key** with more than one server, do these steps. Deploy each one to all servers before the next.

1. Add the new key as a key that is accepted: `Sessions::new(old).also_accept(new)`.
2. Swap them: `Sessions::new(new).also_accept(old)`. New sessions use the new key, and the old ones still work.
3. After the longest life of a session and of a signed cookie (7 days at the start), remove the old key: `Sessions::new(new)`.

With one server, or when a short sign-out of some users is no problem, step 1 is not needed.

**When the key leaked,** use `Sessions::new(new)` at once, without `also_accept`. All users are signed out.

## Upgrading to v0.28.0

A layout can now take `&PageRequest` as a second argument: `pub fn layout(page: View, request: &PageRequest) -> View` ([ADR 0040](../adr/0040-layout-request.md)).

- **Existing layouts need no change.** `pub fn layout(page: View) -> View` keeps compiling and behaves as before.
- **`App::layout` and `App::page` keep their signatures.** New code uses `weave::Layout`, `App::layout_with` and `App::page_with` when passing either layout form.
- **`weave-build` emits `layout_with` and `page_with`.** Build your app with the matching `weave` and `weave-build` versions.
- **Two new exports in `weave`: `Layout` and `IntoLayout`.** An app that uses `use weave::*` together with another glob import that defines `Layout` must name the one it means.
- **No script or browser package change.** The inline script hashes stay the same as in v0.27.0. Layouts run only on the server.
- **Move shared shells into `_layout.rs`.** A layout that takes `&PageRequest` can call `request.href(...)`, write `aria-current="page"`, and read `request.session()`. The layout receives the same `request.path()` as the page (without the base path).
- **A layout or an island that panics now gives the error page ([#273](https://github.com/chrischeng-c4/weave/issues/273)).** Before, the request task unwound and the browser got no answer. Now one guard covers the layouts and the render step. For a page, an action or a streamed page before its first byte, a panic logs one line with the path. The server drops the headers and cookies of the page and returns the error page with the status 500. When the error page or the 404 page itself panics in this way, the browser gets the built-in page with the same status, with no second try. A static export reports the page with the reason `a layout or an island panicked`.

Install the `weave` command of v0.28.0:

```sh
cargo install --git https://github.com/chrischeng-c4/weave --tag v0.28.0 weave-cli --locked
```

The scripts for forms and links did not change since v0.27.0 (nor since v0.26.0). Their hashes stay the same as in [the v0.26.0 table](#two-apps-on-one-origin).

### Surface v0.28.0

No code of an app changes because of Surface v0.28.0. Its public Rust API, its HTML components and `wasm-bindgen` (`=0.2.130`) do not change. If you serve your own copies of the Surface stylesheet, take the style sheet and the script from the same tag (v0.28.0). Only the first line of the two style sheets changed, naming the new version, so the hash in the address of the style sheet changes. See [Upgrading to v0.28.0](https://github.com/chrischeng-c4/surface/blob/v0.28.0/docs/consuming.md#upgrading-to-v0280) in Surface for the full details.

What is faster in desktop (canvas) text:

- **Text shaped once across widths and alignments** (surface issue 685): `TextSystem` in `surface-wgpu` keeps measured sizes, shaped lines and laid-out buffers in separate caches. It shapes plain text and styled spans once per `(text, style)` and reuses them across widths, alignments and painting. Adding a font clears all text caches.
- **Each text measured at most once per width in one layout** (surface issue 683): `LayoutEngine::compute` memoizes plain text, wrapped text and inline span measurements per `(node, width)` inside a single layout.
- **Faster CJK fallback next to symbol or emoji faces** (surface issue 678): fallback faces whose character map lacks the missing CJK characters are skipped without shaping them.

Limits of the text cache (surface issue 685):

- The caches share a budget of about 107 MiB of heap bytes. Actual memory for long wrapped text can go past 107 MiB for two reasons. First, each cache's large pool may keep one over-budget entry while it is used (dropped after 4,096 idle lookups). Second, the wrapped painted lines cache counts only 256 KiB of text bytes while keeping at least two entries, not the heap bytes of its buffers.
- Very large working sets can shape text again. Surface measured 25 texts of 20,000 characters: 15 of 25 were shaped again on the first repaint, and 1 of 25 per frame after that.

An app that names Surface crates in its `Cargo.toml` must give each of them the same revision as Weave (`e9139236bfa041bc5edb01d70c724d0b7f8596ed`): `surface`, `surface-app`, `surface-material`, `surface-material-html`, `surface-material-tokens` and `surface-platform`. Copy the revision from the root `Cargo.toml` of Weave v0.28.0. An app that names no Surface crate has no revision to change.

### Known limits

The limits listed in [Upgrading to v0.27.0](#upgrading-to-v0270) remain: this release does not change them.

New in this release:

- **A real window of a desktop app was not checked** with Surface v0.28.0 in Weave. The benchmark for [issue 275](https://github.com/chrischeng-c4/weave/issues/275) uses a fixed cell and does not shape real text or run `surface-wgpu` ([desktop cost](desktop-cost.md#surface-v0280-candidate-2026-12-31)).
- **The CJK fallback shortcut** (surface issue 678) runs the full fallback path if any character in the missing clusters is outside the safe CJK set or if there are more than 32 distinct missing characters. Without the six added faces, Surface measured the 200 Chinese characters taking about 5% longer.
- **The text cache limits** listed above under [Surface v0.28.0](#surface-v0280).

## Upgrading to v0.27.0

`weave build --release` now writes `<file>.br` with Brotli level 11 (window 22) beside each file of the browser package that becomes smaller, and the server reads and verifies those files instead of compressing them ([ADR 0039](../adr/0039-brotli-files-at-build.md)).

- **The `browser file:` line changed.** It now prints `brotli level 11` in place of `brotli level 6`. Update any script that reads `brotli level 6`.
- **The 300,000-byte warning now compares Brotli level 11,** matching the bytes that a browser downloads from a release build.
- **The package folder and a static export hold `.br` files** beside the package files. A deployment tool that copies only `.js` and `.wasm` leaves them out, which is safe: the server falls back to level 6 compression.

Install the `weave` command of v0.27.0:

```sh
cargo install --git https://github.com/chrischeng-c4/weave --tag v0.27.0 weave-cli --locked
```

The scripts for forms and links did not change since v0.26.0, so their hashes stay the same as in [the v0.26.0 table](#two-apps-on-one-origin).

### Surface v0.27.0

All changes in Surface v0.27.0 are in desktop (canvas) drawing. The HTML components, the public Rust API and `wasm-bindgen` (`=0.2.130`) do not change. If you serve your own copies of the Surface stylesheet, take the stylesheet and the script from v0.27.0: only the first line of the stylesheet changed, naming the new version. See [Upgrading to v0.27.0](https://github.com/chrischeng-c4/surface/blob/v0.27.0/docs/consuming.md#upgrading-to-v0270) in Surface for the full details.

- **Default text and added fonts** (surface issue 670): with bundled fonts, an app that adds a face such as Menlo sees its default text return to the bundled Noto Sans CJK TC, and widths change. An app that adds no font does not change. To keep the added face, name its family with `FontFamily::Named("Menlo".into())` in `TextStyle`.
- **Accents over their own letter** (surface issue 676): combining accents on letters such as `ź` and `ć` now stand over or under their own letter instead of the next character.
- **Scrollbars and focus rings of Material components** (surface issue 653): scrollbars use the content color of their surface (`on_surface`, or `inverse_on_surface` on a plain tooltip) instead of a fixed dark color. A scrolling Basic dialog keeps its content clear of the bar. A panel that can take focus (a dialog, sheet, picker or menu panel) no longer shows a focus ring after a pointer click on its padding; keyboard and assistive focus still do.
- **Character grids after adding a font:** after `add_font`, `add_shared_font` or `add_font_file`, `CellGrid` draws all rows with the added font, including rows drawn before.

An app that names Surface crates in its `Cargo.toml` must give each of them the same revision as Weave: `surface`, `surface-app`, `surface-material`, `surface-material-html`, `surface-material-tokens` and `surface-platform`. Copy the revision from the root `Cargo.toml` of Weave v0.27.0. An app that names no Surface crate has no revision to change.

### Known limits

The limits listed in [Upgrading to v0.26.0](#upgrading-to-v0260) remain: this release does not change them.

New in this release:

- **Safari tests run only in an automation window** on a macOS runner (`examples/qualify`). A normal Safari window, a real iPhone and an Android phone are not tried yet.
- **The iOS simulator is not reliable,** so there is no automatic job for it ([ADR 0029](../adr/0029-browser-qualification.md#the-ios-simulator)).
- **`brotli_static` of nginx and `precompressed` of Caddy were not tried** with the `.br` files of a static export.

## Upgrading to v0.26.0

`weave build` now builds an app whose `[lib] name` differs from its package name: it finds the WebAssembly file under the name that Cargo gives it. An app without `[lib] name` needs no change: its files, URLs and server stay the same. The change is in the `weave` command, so install the one of v0.26.0: `cargo install --git https://github.com/chrischeng-c4/weave --tag v0.26.0 weave-cli --locked`.

`weave build --release` now prints the size of the browser file, and warns above 300,000 bytes with Brotli.

A body over `App::body_limit` now gets its 413 in Firefox too ([#235](https://github.com/chrischeng-c4/weave/issues/235)). Before the 413 of a form action, a server function or a route of `App::api`, the server reads and throws away the rest of the body, at most 20 times the limit plus 64 KiB and until `App::timeout`. No code change is needed. Such a request can now use more incoming traffic and lasts until the client has sent the body. When the declared length has more left than that bound, the server reads none of it and answers at once, as before; Firefox then shows a network error. An app with `timeout(None)` has no time bound for this. See [ADR 0038](../adr/0038-refused-request-bodies.md).

In Firefox, a page load that keeps the page, such as an answer with status 204, no longer ends the post of an enhanced form ([#236](https://github.com/chrischeng-c4/weave/issues/236)). This is corrected for a post whose body fits into the quota of `keepalive`, 64 KiB together with the other `keepalive` requests of the page. A larger post is sent as before, and so is each post of a page that a service worker controls. While a post waits, its body uses the quota, so a `keepalive` request of your own code has less room. A page that has 256 `keepalive` requests of its origin waiting now gets `network` for a post. If your code wraps `window.fetch`, check it: a wrapper that waits for a task before it calls the real `fetch` makes a post over the quota end with `network`, and it is not sent; one that calls the real `fetch` and then rejects by itself in the same task makes the script send a post twice. See [ADR 0011](../adr/0011-server-functions-and-progressive-forms.md), decision 18.

### Two apps on one origin

A form that posts to another Weave app on the same origin, or is redirected there, now loads that app as a whole page ([#234](https://github.com/chrischeng-c4/weave/issues/234)). Before, the content of the other app came into the page of the first one. So did a link from an app at the root to an app without `App::package`. The action still runs one time.

- In most cases `data-weave-reload` on such a form is no longer needed. It can stay. [The guide](small-browser-file.md#forms) says when to keep it, for example for a large upload.
- Update both apps. This matters when one app is at the root, or its prefix is the start of the other one (`/shop` and `/shop/admin`). A form in a page of an older app to the other app still needs the attribute. So does a form from the outer app to an older inner app that answers with a page, and not a redirect.
- In an app with `App::base_path`, a form that posts to an address outside of the prefix, or is redirected there, now loads that address as a whole page, also when no other Weave app is there.
- An app below a prefix can now answer 412 to a post from the page of another app, before its middleware runs. The browser then sends the form again by itself, so a log of a proxy shows two posts.
- A post of an enhanced form now has the header `content-language: x-weave`, and its `referer` is the address of the page, also when the page has the policy `no-referrer`. After a redirect to another origin it has no `referer`.
- `<meta name="weave-base-path">` has a prefix with other than ASCII characters in its encoded form, `/caf%C3%A9`.

The scripts of Weave that handle forms and links changed, so their hashes changed; the table has the new values. The policy that Weave sets has the new ones. Act only when something else sets the policy: a page that sets `content-security-policy` or `-report-only` itself, a proxy, a middleware, or a recorded page of your tests.

| Script | Hash in v0.26.0 |
|---|---|
| Enhanced forms, on a page without `<main data-weave-shell>` | `sha256-pMEllialqvg1X06SBMErsjIUD4nRW3IESiItP63n2jA=` |
| Links and enhanced forms, on a marked page (the default) | `sha256-LzQgjLUCnLecbfRx6Xe/VTWtTHsLYDT3gM32qh5/YyQ=` |
| Links alone, on a marked page with `enhance_forms(false)` | `sha256-2Im2DVnUotY6k8F7jEtltZ799c/DG/22PTENR6Mthvs=` |

The scripts of `<Suspense>` did not change. These values change when a script changes, so take them from the release that you run.

[The guide](small-browser-file.md#forms) has the rules, and [ADR 0011](../adr/0011-server-functions-and-progressive-forms.md), decision 17, the reasons.

### Desktop apps

The cost of one change in a desktop app with many tabs now has numbers: see [the cost of one change](desktop-cost.md).

### Surface v0.26.0

Surface moves from v0.25.0 to v0.26.0. Its public Rust API, its HTML, its CSS and its JavaScript do not change, and `wasm-bindgen` stays `=0.2.130`. So no code of an app changes because of Surface.

- Some very long texts could stop an app. They are laid out now, and some other very long texts take much less time. **An app that shows text of other people should update.**
- `CellGrid` draws a terminal with Chinese text faster.

An app that names Surface crates in its `Cargo.toml` must give each of them the same revision as Weave: `surface`, `surface-app`, `surface-material`, `surface-material-html`, `surface-material-tokens` and `surface-platform`. Use the revision that the root `Cargo.toml` of Weave v0.26.0 names. An app that names no Surface crate has no revision to change.

### Known limits

The limits that "Upgrading to v0.25.0" lists for [#234](https://github.com/chrischeng-c4/weave/issues/234), [#235](https://github.com/chrischeng-c4/weave/issues/235), [#236](https://github.com/chrischeng-c4/weave/issues/236) and [#243](https://github.com/chrischeng-c4/weave/issues/243) are gone, except for these parts:

- **Firefox, a post that does not use `keepalive`:** a post whose body does not fit into the 64 KiB quota, and each post of a page that a service worker controls, still ends when a page load keeps the page, although the server can have got it.
- **Firefox, a body over the bound of the 413:** when the declared length has more left than 20 times the limit plus 64 KiB, the server reads none of it, and Firefox shows a network error, not 413. The routes of `App::merge`, a 413 of a layer of `App::middleware` and a 413 of a proxy are not covered. [ADR 0038](../adr/0038-refused-request-bodies.md) has the other cases.
- **Two apps on one origin:** a form between an updated app and an older one can still need `data-weave-reload`: see [Two apps on one origin](#two-apps-on-one-origin).

These limits stay:

- **The checks of soft navigation by hand in Safari and with a screen reader are not done** ([the steps](soft-navigation-checks.md), [#205](https://github.com/chrischeng-c4/weave/issues/205)).
- **Not tried:** the small build on Windows, a real phone, and two apps or soft navigation behind a real proxy product.
- **`App::api` is not tried behind a real reverse proxy, and not in Safari.** Its origin check depends on the headers that the proxy sends: see `Security::trust_origin` in [the guide](small-backend.md).
- **Back and Forward in Firefox:** some cases stay. [Upgrading to v0.24.0](#upgrading-to-v0240) lists them.

## Upgrading to v0.25.0

No code change is needed. An app that does not call `App::api` behaves as before, and its browser file does not change by this.

### A small backend

`App::api(router)` is new. It adds the axum routes of a small backend below `/api/*`, with the rules of Weave around them: the check of the origin, `App::timeout`, `App::body_limit`, `App::state` and `App::sessions` as extensions, and its own errors (403, 404, 405, 413, 500) as JSON. [The guide](small-backend.md) says how to use it, and when an app needs a backend of its own.

`App::merge` does not change. **To move routes from `App::merge` to `App::api`,** check these points first:

- A change (each method but GET, HEAD and OPTIONS) from another origin, also a sibling subdomain, now gets 403. Leave a webhook, and a route that a page of another origin calls, in `App::merge`. Behind a proxy that changes `Host`, call `Security::trust_origin` with the public origin.
- A handler that is still waiting at an `.await` when `App::timeout` (30 seconds at the start) ends gives 500, and it stops there.
- The limit for the body is `App::body_limit` (1 MiB at the start) for extractors that read the whole body, and no longer the 2 MB of axum. A handler that takes the raw `Body` or `Request` has no limit. One route can set another with a layer `DefaultBodyLimit` of its own. One in `App::middleware` has no effect on these routes.
- The answers have `cache-control: no-store`, unless the route sets another.
- A `.fallback()` of the router is no longer used. An unknown path below `/api/` gives 404 as JSON in place of the 404 page, also for a path beside the routes that stay in `App::merge`.
- A path cannot be in both when `App::merge` has it with `any(…)` or a `.fallback()`: axum panics at the start of the server.
- A 405 has a JSON body, unless the router has its own `method_not_allowed_fallback`; so has a 413 that was a plain text.

`Cookie` can now be a part of the answer of an axum handler, also in `App::merge`: `(cookie, StatusCode::NO_CONTENT)`.

`examples/approvals` uses `App::api`.

### Surface v0.25.0

Surface moves from v0.24.0 to v0.25.0. Surface v0.25.0 differs from v0.24.0 only in its version number and its docs. So no code of an app changes because of Surface.

An app that names Surface crates in its `Cargo.toml` must still give each of them the same revision as Weave: `surface`, `surface-app`, `surface-material`, `surface-material-html`, `surface-material-tokens` and `surface-platform`. Use the revision that the root `Cargo.toml` of Weave v0.25.0 names. `wasm-bindgen` stays `=0.2.130`. An app that names no Surface crate has nothing to do here.

### Known limits

- **The checks of soft navigation by hand in Safari and with a screen reader are not done** ([the steps](soft-navigation-checks.md), [#205](https://github.com/chrischeng-c4/weave/issues/205)).
- **Not tried:** the small build on Windows, a real phone, and two apps or soft navigation behind a real proxy product.
- **`App::api` is not tried behind a real reverse proxy, and not in Safari.** Its origin check depends on the headers that the proxy sends: see `Security::trust_origin` in [the guide](small-backend.md).
- **Firefox:** a body far over `App::body_limit` shows a network error, not 413 ([#235](https://github.com/chrischeng-c4/weave/issues/235)). A page load that stays on the page ends the post of an enhanced form, although the server got it ([#236](https://github.com/chrischeng-c4/weave/issues/236)).
- **Back and Forward in Firefox:** the cases that stay are listed in [Upgrading to v0.24.0](#upgrading-to-v0240). None of them is fixed in this release.
- **Two apps on one origin:** a form that posts to another Weave app puts its page into the old one. Put `data-weave-reload` on such a form ([#234](https://github.com/chrischeng-c4/weave/issues/234)).
- **A library name of its own:** `weave build` fails when the `[lib] name` of the app differs from its package name ([#243](https://github.com/chrischeng-c4/weave/issues/243)).

## Upgrading to v0.24.0

No code change is needed in most apps. An app has to act when something other than Weave sets its content security policy, or when it uses the canvas tabs of Surface, or paints or measures the canvas with code of its own: see [Surface v0.24.0](#surface-v0240). We found no public Rust item of the Weave crates that was removed or changed its signature.

### Content security policy

Both scripts of Weave that handle forms and links changed, so their hashes changed. The policy that Weave sets has the new ones. Act only when something else sets the policy: a page that sets `content-security-policy` or `-report-only` itself, a proxy, a middleware, or a recorded page of your tests.

| Script | Hash in v0.24.0 |
|---|---|
| Enhanced forms, on a page without `<main data-weave-shell>` | `sha256-JQMRUxnRtZIiV3Oks4e5d4W86XLIxWcwUiNTAxuMMBQ=` |
| Links and enhanced forms, on a marked page (the default) | `sha256-6DJisSO+9Dr9NLpzRkmpG3rOY4Gz0aYb+fdH5PeZqVA=` |
| Links alone, on a marked page with `enhance_forms(false)` | `sha256-I+n5K/rdPN3ApMrCdOKyjTCEKIf4+/o5Vk46H63sNA4=` |

The scripts of `<Suspense>` did not change. These values change when a script changes, so take them from the release that you run.

### Back and Forward in Firefox

Both cases that "Upgrading to v0.23.0" lists as known limits are fixed ([#242](https://github.com/chrischeng-c4/weave/issues/242)):

- **Forward while Back still loads a page** keeps the page that Forward goes to, with what the user typed or the answer to a form. Before, the page of Back took its place.
- **Back to an earlier page showed a later one.** The cause was not the speed of the user: Firefox kept one page for several entries of the history. The script now sees that and loads the right page. The page is then loaded again, so text that was typed there is gone, as after each Back that loads a page.

In Chromium, Back and Forward work as before.

What stays in Firefox:

- A page load that starts ends the event streams and the running requests of the page, also when Forward drops that load. An island in the shell does not get an `error` event then. Call `reopen()` when the stream must go on. Chromium keeps the stream.
- Firefox before version 147 has no Navigation API. There, the second case is not fixed.
- When two entries of the history differ only in the fragment, a step from another page to one of them can load the page again, although its content was right. Text typed there is then gone.
- A click on the page between Back and Forward, while the page of Back still loads, ends the correction of the first case.
- When a page load of Back ends without a new page, for example with status 204, and the user goes Back or Forward without a click in between, the event streams and the requests that the page started since then end.

### Surface v0.24.0

Surface moves from v0.23.0 to v0.24.0. An app that names Surface crates in its `Cargo.toml` must give each of them the same revision as Weave. `wasm-bindgen` stays `=0.2.130`. An app that names no Surface crate and uses neither `weave-surface` nor `weave-desktop` has nothing to do here.

The change is in canvas text, which a desktop app shows. The HTML components did not change: only the first line of their style sheet names the new version. If you serve your own copies, take the style sheet and the script from the same revision. The public API of Surface only has additions, and we expect no build to stop.

The full notes are in ["Upgrading to v0.24.0" of Surface](https://github.com/chrischeng-c4/surface/blob/4de480238015e1eca235c7b3970bdbf4b39830ba/docs/consuming.md#upgrading-to-v0240).

**Canvas text can wrap at words.** `Node::text_wrap(TextWrap::words().max_lines(2))` breaks static text between words only, stops at the line limit and ends what it cuts in an ellipsis. A node without this option is as before.

**The labels of canvas tabs use it,** at a text scale up to 1. Check these points if your app has canvas tabs:

- A label has at most two lines, or one line when its tab has an icon. What does not fit ends in an ellipsis. Screenshot and layout tests can change.
- `TabBarOptions::fit_labels` no longer counts a cut label as a fit, so it can report a tab that it accepted before. Give that tab a shorter visible label and keep the full accessible name.
- `fit_labels` reserves the padding of `tab_bar_with_badges`. With `tab_bar` and `tab_bar_with_display_contrast`, the label of a primary tab with an icon can still be cut when it is within 4 dp of the limit.
- Above a text scale of 1, labels wrap as before.

**Code of your own that paints or measures the canvas:**

- A wrapped node paints as the new `ExtendedPaintOp::WrappedText`. A painter that reads the extended paint list and ignores the operations that it does not know now misses the tab labels. Handle the new operation. A test that looks for a tab label in the paint list must look for it too.
- `TextMeasurer` has a new method, `measure_wrapped`, with a default. A measurer that does not override it only limits the height to the line limit and reports no cut. The one of `weave_desktop::testing::Harness` also ignores the width, so it measures each label as one line.

### Known limits

- **The checks of soft navigation by hand in Safari and with a screen reader are not done** ([the steps](soft-navigation-checks.md), [#205](https://github.com/chrischeng-c4/weave/issues/205)).
- **Not tried:** the small build on Windows, and two apps or soft navigation behind a real proxy product.
- **Firefox:** a post with a body far over `App::body_limit` shows a network error, not 413 ([#235](https://github.com/chrischeng-c4/weave/issues/235)). A page load that stays on the page, such as an answer with status 204, ends the post of an enhanced form, although the server got it ([#236](https://github.com/chrischeng-c4/weave/issues/236)).
- **Two apps on one origin:** a form that posts to another Weave app puts its page into the old one. Put `data-weave-reload` on such a form ([#234](https://github.com/chrischeng-c4/weave/issues/234)).
- **A library name of its own:** `weave build` fails when the `[lib] name` of the app differs from its package name ([#243](https://github.com/chrischeng-c4/weave/issues/243)).
- The cases of Back and Forward that stay in Firefox are in [the section above](#back-and-forward-in-firefox).

## Upgrading to v0.23.0

No code change is needed in most apps. Install the `weave` command again: without it, you do not get the new build settings for the browser file. An app has to act when it sets its own content security policy, when it sets `lto` in its release profile, or when it uses a part of Surface that changed: see [Surface v0.23.0](#surface-v0230). We found no public Rust item of the Weave crates that was removed or changed its signature. `weave_surface` re-exports items of Surface, and some of those changed.

### Install the `weave` command again

`weave build --release` now builds the browser file for size. The command does this, not the `weave` dependency of your app. Use the tag of your dependency:

```sh
cargo install --git https://github.com/chrischeng-c4/weave --tag v0.23.0 weave-cli --locked
```

It builds the browser half with `opt-level = "s"`, `lto = "fat"` and `codegen-units = 1`. The server build, `weave dev` and `weave build` without `--release` get no new setting. The file of the example `surface-showcase` had 371,334 bytes in CI with v0.22.0, and has 207,176 with v0.23.0. The icons of Surface v0.23.0 have a part in this. A clean release build took about 2 seconds longer. Speed was measured only on one test app on one Mac. See [ADR 0035](../adr/0035-wasm-size-and-splitting.md) and [the guide](small-browser-file.md).

Check these points:

- **A key that you set wins,** key by key: in `[profile.release]` of the `Cargo.toml` at the root of your workspace, in the config files of Cargo, or in `CARGO_PROFILE_RELEASE_*`. A profile in a member of a workspace does not count, as in Cargo. `cargo --config` and custom profiles are not read.
- **An `lto` that you set now runs for the browser file.** Before, Cargo left it out without a message.
- **If you set `opt-level = "s"` and `codegen-units = 1` to make the file small,** you can remove them. Your server then gets the defaults of Cargo again.
- **A release build can fail where it did not.** When two dependencies export the same `#[no_mangle]` name, set `lto = false`. A build script that reads `OPT_LEVEL` as a number needs `opt-level = 3`.
- **To turn it off,** set all three keys in the `Cargo.toml` at the root of your workspace. They apply to the server too:

  ```toml
  [profile.release]
  opt-level = 3
  lto = false
  codegen-units = 16
  ```

### Content security policy

Both scripts of Weave that handle forms and links changed, so their hashes changed. The policy that Weave sets has the new ones. Act only when something else sets the policy: a page that sets `content-security-policy` or `-report-only` itself, a proxy, a middleware, or a recorded page of your tests.

| Script | Hash in v0.23.0 |
|---|---|
| Enhanced forms, on a page without `<main data-weave-shell>` | `sha256-cNwPbQKw7jcs+8y3Z492cQbyBH2XxCYYyJVfmOnW6pw=` |
| Links and enhanced forms, on a marked page (the default) | `sha256-68S8ujIC+9gE9mH5qlZsT6Urs/3HWLcNjzN//YJDQ/Q=` |
| Links alone, on a marked page with `enhance_forms(false)` | `sha256-3vbsu/SgD90stdl04VBdqGIm1qO53AYXRVsJUwGSIdo=` |

The scripts of `<Suspense>` did not change. These values change when a script changes, so take them from the release that you run.

### Back and Forward in Firefox

The two faults that "Upgrading to v0.22.0" lists as known in Firefox are fixed ([#182](https://github.com/chrischeng-c4/weave/issues/182)). After a Back that loaded a whole page, Forward and a second Back now show the right page. A `beforeunload` handler that objects adds no history entry. There is nothing to change in your code.

### A guide and an example

- [Keep the browser file small, and run two apps on one host](small-browser-file.md).
- [`examples/console`](../../examples/console) shows soft navigation with a shell, sessions and an event stream. The section "Soft navigation" of the [README](../../README.md#soft-navigation) says what belongs into the shell and what an app has to watch.

### Surface v0.23.0

Surface moves from v0.22.0 to v0.23.0. An app that names Surface crates in its `Cargo.toml` must give each of them the same revision as Weave. `wasm-bindgen` stays `=0.2.130`. An app that names no Surface crate and uses neither `weave-surface` nor `weave-desktop` has nothing to do here.

The full notes are in ["Upgrading to v0.23.0" of Surface](https://github.com/chrischeng-c4/surface/blob/2c171d7cc86a4f89ae4fb9ba5c48e40e9bffedba/docs/consuming.md#upgrading-to-v0230).

**Icons can stop a build.** `weave_surface::MaterialSymbol` and `surface_material_tokens::MaterialSymbol` are no longer an enum. Each icon is an associated constant, so that the browser file holds only the icons that your code names. `MaterialSymbol::Add` and the HTML builders work as before. These can stop compiling:

- `use MaterialSymbol::Add;` or `use MaterialSymbol::*;`. Write `MaterialSymbol::Add`.
- A cast such as `symbol as usize`. Use `symbol.index()`.
- A `match`, `matches!`, `if let` or `let else` on a `&MaterialSymbol` or an `Option<&MaterialSymbol>`. Match `*symbol`, or `found.copied()`.
- A `match`, `matches!`, `if let` or `let else` on a symbol in a `const fn` or in the value of a `const`. Compare `symbol.index()` with a constant.
- `std::mem::discriminant` of a symbol, which a lint that is deny by default refuses.
- `std::mem::transmute` between a symbol and a small integer. Use `symbol.index()`, or `MaterialSymbol::ALL[index]` for the other way.

`MaterialSymbol::ALL` and `MaterialSymbol::from_name` still work, but they bring the paths of all icons into your file. `weave_surface::desktop::MaterialSymbol`, the type of the desktop components, did not change.

**The open button of a FAB menu is now a close button** (`weave_surface::fab_menu`).

- The button keeps one name while the menu opens and closes. A screen reader hears the menu name and "expanded". `FabMenuOptions::close_label` is not read out any more. A test that finds the open button by that name must use the menu name and `aria-expanded="true"`.
- While the menu is open, the button is a circle with a smaller icon. With the container palettes (`PrimaryContainer` is the default) and with `Surface`, its color changes too. Screenshot tests can change.
- Take the style sheet and the script from the same revision, if you serve your own copies. The routes of `weave-surface` do this for you.
- Render a server-open menu again, if you cache its markup. Markup of your own needs `aria-label` on the button.

**Canvas menus follow Material 3 more closely,** in a desktop app. No public name of Surface was changed or removed. What can change:

- `context_menu_custom` and `ContextMenuState::render_custom`, the menus that you build with `Theme::menu_at`, `Theme::menu_item` and `Theme::menu_item_with`, and the menus of the split button, of `Theme::fab_menu` and of the button group overflow: background, row width, padding, icon color, text size, hover, focus and press layers, and the focus ring. Screenshot and layout tests can change. `context_menu`, `anchored_menu` and `MenuController` use the command menu, which this change does not restyle. `weave_surface::desktop::menu_item` makes an entry of that menu.
- With a right-to-left direction, a `menu_at` menu (and so `context_menu_custom`) mirrors each row whose root node has the role `Role::MenuItem`. If you mirrored rows by hand, by the order of the children, remove that, or a row is mirrored two times.
- The open button of the canvas FAB menu (`Theme::fab_menu`) keeps the name `open_label`. Before, it took `close_label`. A test that finds it by that name must use `open_label`.
- In every area with a scrollbar that stays visible, the focus ring ends beside the bar.

**A grid of cells** splits many rows with Han characters faster. The picture is the same, and there is nothing to change.

### Known limits

- **The checks of soft navigation by hand in Safari and with a screen reader are not done** ([the steps](soft-navigation-checks.md), [#205](https://github.com/chrischeng-c4/weave/issues/205)).
- **Not tried:** the small build on Windows, and two apps or soft navigation behind a real proxy product.
- **Firefox:** in two cases the page that shows at the end is not the one of the last step ([#242](https://github.com/chrischeng-c4/weave/issues/242)). Forward while Back still loads a page ends on the page of Back. And after Forward, a Back at once, while that page still loads again, can have no effect. The second case was seen in a test, and its cause is not proven.
- **Firefox:** a post with a body far over `App::body_limit` shows a network error, not 413 ([#235](https://github.com/chrischeng-c4/weave/issues/235)). A page load that stays on the page, such as an answer with status 204, ends the post of an enhanced form, although the server got it ([#236](https://github.com/chrischeng-c4/weave/issues/236)).
- **Two apps on one origin:** a form that posts to another Weave app puts its page into the old one. Put `data-weave-reload` on such a form ([#234](https://github.com/chrischeng-c4/weave/issues/234)).

## Upgrading to v0.22.0

No code change is needed in most apps. An app has to act when it writes `<main data-weave-shell>`, when it calls `join_base_path(base, "/")`, or when it uses `weave-browser-test` from more than one thread in one test. For an app with `weave-surface`, and for a desktop app, read [Surface v0.22.0](#surface-v0220) too. We found no public Rust item of Weave that was removed or changed its signature.

### A home page below a base path

With a base path, `join_base_path("/prefix", "/")` now gives `/prefix/`. Before, it gave `/prefix`. Check each place where your code calls it with `"/"`:

- Code that appends to the result now gets `//`.
- A comparison with `/prefix` is now false.
- A cookie with the result as its `Path` no longer applies to a request for `/prefix`.

An empty path still gives `/prefix`. Without a base path, nothing changes. The addresses that Weave itself writes do not change.

### Pages with `<main data-weave-shell>`

**Without the attribute, nothing changes.** Such a page gets the same script with the same hash as in v0.21.0.

With the attribute, soft navigation is now on, with no change of your code. A click on a link between two pages of the same shell replaces only `<main>`, and Back and Forward do the same. v0.21.0 said to leave the attribute alone: if you wrote it anyway, check this section. To opt out, remove the attribute, or put `data-weave-reload` on a link or on an element around it. For a form, the attribute counts only on the `<form>` itself. `App::enhance_forms(false)` does not turn the links off. The rules are in [ADR 0031](../adr/0031-soft-navigation.md).

**Sign-in and users.**

- Give the login page a shell name of its own, for example `data-weave-shell="login"`.
- With `App::sessions`, after the session value changed, a click loads a whole page, and so does a form that leads through a redirect. **The answer to a form without a redirect is still put into the old shell,** even when it has another shell name. Redirect after a sign-in and a sign-out, or put `data-weave-reload` on those forms.
- An app with a login of its own must do the same itself: write the user and the role on the document, for example `<Head><html data-user=key/></Head>`. Without that, a click can put the content of one user into the shell of another.
- Do not mark a page that sets a public `cache-control` itself and is also sent to users with a session.

**Content security policy.** A marked page now has the script for links, in the place of the form script, also without a form. The hashes in v0.22.0 are:

| Script of a marked page | Hash |
|---|---|
| Links and enhanced forms (the default) | `sha256-MjKir8c6ik37AyYnC9zFG3ns+yE13YnBMkoZYKt4VdU=` |
| Links alone, with `enhance_forms(false)` | `sha256-U/e6NnSSY42Vf5aCHtGwJffwa+Ga561CMFWL17B4m4s=` |

The policy that Weave sets has the right one. Act only when something else sets the policy. These values change when the script changes, so take them from the release that you run.

- A page that sets `content-security-policy` or `-report-only` itself gets no frame, so its links load whole pages. It still has the script, which also does its forms when enhanced forms are on. Allow the script in your policy. Without that, the browser blocks it, and the page works as without JavaScript.
- A policy of a proxy or a middleware is not seen by Weave, so links are swapped there. It must allow the script and let `fetch` reach the site itself (`connect-src 'self'`). In an app with islands, a marked page needs the hash of the loader and `'wasm-unsafe-eval'` too, also without an island.

**Code that expects a whole page load.** The document now lives on from page to page.

- `DOMContentLoaded` and `load` do not fire again, and the scripts of the shell do not run again. A listener on an element inside `<main>` is lost with the element. Listen on `document`, or start again at the event `weave:after-swap`. `weave:before-swap` fires before the old `<main>` goes. Both also fire for each late part of a page that streams.
- An inline script that counts page views runs one time. Count at `weave:after-swap`, and only when the address changed: the event also fires after an enhanced form, also one with errors, and for each late part of a page that streams.
- A `beforeunload` handler now runs before each soft navigation too. Use it only to ask the user: a handler that closes a connection would close it at a click, while the page stays.
- Of the head, only `<title>`, `<meta name>`, `<meta property>` and the canonical link follow the new page. Icons, `alternate` links and JSON-LD in the head stay those of the first page.
- The shell stays as it is: the text of the menu, a `class="active"` and the props of its islands. Only `aria-current` of its links follows.
- The islands in `<main>` are unmounted and new ones are mounted. Those in the shell go on. A `shared_signal` keeps its value. If you mount with `mount_islands_with_handles`, unmount and mount yourself at the two events.
- `history.state` is not `null` any more, and the script takes over the scroll position of Back and Forward. An island that adds a history entry keeps the mark of Weave: `pushState({...history.state, tab: 2}, "", url)`.
- Back and Forward load the region again. A half-filled form is empty after that.
- After a navigation, the focus goes to the target of the fragment, to the first invalid or `autofocus` field, to the `<h1>`, or to `<main>`. Give each page an `<h1>`. A modal `<dialog>` in the shell keeps the focus: close it at `weave:before-swap`.
- When the user follows a link while a post is on its way, the server gets the post, but its answer is not shown: no message, no errors and no event. This is also so for a click that only ends in a download.
- Until the new `<main>` is there, the old one has `aria-busy="true"`. The browser shows no progress of its own, so style it, for example `main[aria-busy="true"] { opacity: .6 }`.

**Pages with `<Suspense>`.** After a click, Back or Forward, the fallbacks show at once, and each part goes to its place when it arrives.

- Code that runs at `weave:after-swap` runs for the new `<main>` and again for each part that arrives after it. Make it safe to run more than one time.
- A click on a link, Back or Forward to another region ends the request, and the server drops the futures that are not done. Work that must finish does not belong into the future of a `<Suspense>`.
- The focus is chosen when the new `<main>` is there. An `<h1>`, a field with `aria-invalid` or an `autofocus` in a late part does not get it. A fragment target in a late part is scrolled to when it comes, but does not get the focus either. Put the `<h1>` outside of the `<Suspense>`.
- When the connection breaks, the fallbacks stay. They also stay when a click on a link ends the request and then brings no other region, for example a download from a link without `download`.
- A script in a late part does not run. A `<style>` or a script in a late part or in a fallback, or a stylesheet in one outside of `<main>`, makes the result depend on the speed of the server: put them into the layout, outside of `<main>`. A part for a place in the shell is dropped.
- After Back or Forward, the script sets the saved scroll position again after each part, until the user scrolls with a wheel, presses a key, or presses on the page. A drag of the scrollbar does not count.
- A browser that cannot read an answer piece by piece waits for the whole answer.

**The server.**

- **A click that ends in a whole page load can reach the server two times:** first from the script, then from the browser. This is so also for a plain link to a page of another shell or without the attribute. Think of rate limits, view counts and messages that are shown one time. `data-weave-reload` on the link avoids it.
- So a link that starts a download, or a `GET` that changes something, needs `download` or `data-weave-reload`. A link that redirects to another origin, such as a start of OAuth, needs `data-weave-reload` too.
- A middleware sees a click as `sec-fetch-mode: cors` and `sec-fetch-dest: empty`, not as `navigate` and `document`.
- A page whose `<main>` has a `<style>` or a script that runs, outside of its late parts, loads as a whole page. So does a page with other attributes on `<html>` or `<body>`, another `<base>` or `<meta http-equiv>`, or other stylesheets, styles or scripts outside `<main>`, than the page before. A `nonce` that differs for each request makes every click load a whole page.
- A form that leads through a redirect to another shell, to another session, to other attributes on `<html>` or `<body>`, or to a page without the attribute, now loads that page as a whole. A message that is shown only one time can be lost there.

**Not done yet, and not tested.** The example app and the guide are not there ([#205](https://github.com/chrischeng-c4/weave/issues/205)). The browser tests of late parts also ran in Firefox. The other browser tests of soft navigation ran only in Chromium. Safari, a screen reader, a real `beforeunload` dialog and the count of page views in an analytics product were not tried.

**A known fault in Firefox** ([#182](https://github.com/chrischeng-c4/weave/issues/182), seen in Firefox 162):

- After a Back or Forward that loaded a whole page, a step the other way, for example Forward after such a Back, can show the page that was left just as it was then, with its old content and address. A page with the script of the enhanced forms had this already in v0.21.0.
- On a marked page, when a `beforeunload` handler objects to a Back or Forward and the page is left all the same, the history can get one entry more.

### Browser tests with `weave-browser-test`

This matters only to tests that use this crate.

- **At most `WEAVE_BROWSER_LIMIT` tests on the computer have a browser at the same time,** over all test programs. Without the variable it is a quarter of the cores, and at least 2. A value that is not a whole number of at least 1 stops the test.
- **A test that waits for a place says so** on the standard error stream after 5 seconds. The wait is not part of the time limits of `Page`, but a limit of your CI job still counts it.
- **Pages of one thread share one place.** A test that opens pages from several threads, also through a multi-thread runtime, takes one place for each, and can wait forever.
- **A browser ends with its test program** on Linux and macOS, also after `kill -9`, and its profile is removed. There, `/bin/sh` must exist, and `/tmp/weave-browser-slots` must be writable. On macOS a browser can still survive a `kill -9` in one rare case. See [ADR 0034](../adr/0034-browser-limit-and-cleanup.md).

### Other changes

- A page costs the server less CPU time. The HTML is the same, and there is nothing to change. See [the cost of a page on the server](render-cost.md).
- **A static file is compressed one time,** at its first request, and the compressed bytes stay in the memory of the server. This is for the browser package, the files of `public/` and the files of `weave_surface::assets_router`. An app usually has nothing to change. See [ADR 0036](../adr/0036-compress-static-files-once.md).
  - Brotli has level 6 for these files. With Brotli, the first request of a file costs more CPU than before, and each new server process compresses again.
  - The server keeps at most 32 MiB of compressed bytes, and 1,024 entries. A file over 8 MiB is not kept: it is compressed for each request, as before.
  - A compressed file that comes from this memory has `content-length`. Before, it was sent in chunks.
  - It is not used in the development mode, with `App::compression(false)`, or for an answer to which a middleware adds a cookie, or which it marks `private`, `no-store`, `vary: cookie` or `vary: *`. It is also not used when a middleware changes the bytes of a file of the package or of `public/`.
- [ADR 0033](../adr/0033-locales.md) (one locale for the server and the islands) and [ADR 0035](../adr/0035-wasm-size-and-splitting.md) (the size of the WebAssembly file) are decisions. Nothing of them is built.

### Surface v0.22.0

Surface moves from v0.21.0 to v0.22.0. An app that names Surface crates in its `Cargo.toml` must give each of them the same revision as Weave. `wasm-bindgen` stays `=0.2.130`. An app that names no Surface crate and uses neither `weave-surface` nor `weave-desktop` has nothing to do here. We found no Surface Rust item that was removed or changed its signature.

Check these points when you use `weave-surface`:

- **Take the style sheet and the script from the same revision,** if you serve your own copies. The routes of `weave-surface` do this for you.
- **A close control closes only its own layer.** In a dialog, sheet or drawer inside another one of the same kind, a close button, close link or scrim closes only the inner one. Before, both closed, and an outer dialog got the same `returnValue`. If your page relied on that, close the outer one in your code. A close link in a modal drawer inside a standard drawer now navigates. A button beside an open overlay in its host closes that overlay alone.
- **Four sizes follow Google's values.** The gap between icon and label of a small extended FAB is 8 (before 12). The weekday names of the date picker use Body Large (before Body Small), so their row is higher. The value bubble of a slider uses Label Large (before Label Medium). The gap between the destinations of a navigation rail is 4 (before 12). Screenshot and layout tests can change. There is no custom property for these: to keep an old look, add your own CSS rule.
- **Three states can be seen now:** a selected row of a segmented list, a selected item of a connected button group that is a link or is in a group without a selection, and a disabled mixed checkbox in forced colors without the script. A rule of your own inside the CSS layer `surface-material`, with the specificity of one class, now competes with the two rules for the list and the group by source order.
- **Code that reads these constants** of `surface_material_tokens::components` gets a new number: `fab::EXTENDED_GAP`, `date_picker::WEEKDAY_TYPE_ROLE`, `slider::VALUE_TYPE_ROLE`, `nav_rail::ITEM_GAP` and `app_bar::ACTION_GAP`.

Check these points in a desktop app:

- **The menu of `MenuController`, and a context menu that is made from menu entries** (`context_menu`, its typeahead forms, `ContextMenuState::render` and `render_with_width`), **are as high as their rows,** so a label that wraps makes its row higher. The menu is placed with that height, and in a low window it scrolls with a scrollbar that stays visible. At the compact and dense densities some of these menus are a little different in size. `context_menu_custom` and `render_custom` do not change.
- **`MenuController::resolve_layout` is now only an estimate.** The drawn menu can be higher. A test reads the computed bounds of the node with the ID of the menu.
- **A grid of cells keeps at most 64 MiB of shaped rows** for each renderer. Before, the limit was 4,096 rows. There is nothing to change.

The full list is in ["Upgrading to v0.22.0" of Surface](https://github.com/chrischeng-c4/surface/blob/v0.22.0/docs/consuming.md#upgrading-to-v0220).

## Upgrading to v0.21.0

No code change is needed in most apps. Check these points first: they can need a change in your code, in your deployment or in your tests. For an app with `weave-surface`, and for a desktop app, read [Surface v0.21.0](#surface-v0210) too.

- **The script of enhanced forms changed, so its hash changed.** Weave writes the hash into the policy that it sets. A page that sets `content-security-policy` itself gets no policy of Weave, so its own rules must allow this script. The hash is the SHA-256 of the text of the script on the page: do not copy a value from an older release. The scripts of `<Suspense>` did not change.
- **The form script is also on a page with a `<Suspense>` that waits,** when enhanced forms are on, also without a form. The next three points apply to such a page too.
- **Back and Forward on a page with the form script** load a page only when the path or the query changes. Before, the script loaded the page at each `popstate`, so also at a click on a link such as `#notes`. That click now loads nothing, and typed text stays. See [ADR 0011](../adr/0011-server-functions-and-progressive-forms.md), decision 16.
- **An island that adds a history entry outside of a click must handle `popstate` itself,** for example after a `fetch`, at a key or from a timer. Until the next click, Back from such an entry to the address that the page had at the last click, swap or load changes the address and loads nothing, so the content stays. Before, the script loaded the page.
- **After Back or Forward to another page, the entry has no `history.state`.** Keep what an island needs in the address. While the page is on its way, the address ends with `?` or `&`. When the user goes on or stops the load, the entry keeps that character.
- **The key function of a `load` can run twice for one change of the key.** It did so before when the change ended a running call. Now it also does so when the load had a key before and the key, the value or the error needs a drop, for example a `String`. The load looks at the key once more, because a drop can write it. So the key function must have no side effects.
- **New names can collide.** `weave::*` now has `Progress`, `weave::http::*` has `File` and `Multipart`, and `weave_surface::*` has `live`, `IntoLive`, `live_tabs` and `selected_tab`. Your own item, or one that a `use` names, wins over `*`, so such code does not change. When a second `*` import has one of these names, the compiler stops with an ambiguity error: import the item that you mean by its name.
- **Two `Response` values are equal only when their headers are equal too.** Compare `text()` when you mean the body. This matters for a `load` that keeps a `Response`: a header such as `date` changes, so its effects run again. `Debug` of a `Response` now shows the headers.
- **The browser package can be larger.** Measured with `examples/approvals`, a release build without `wasm-opt`: an app that uses `Request` with JSON only grew by about 14 KB (4 KB with gzip), for the bytes and headers of an answer. An app with `write` or `write_each` grew by about 11 KB more (3 KB with gzip), for the progress. The code for forms and for `send_with_progress` is only in an app that calls them.
- **Leave `data-weave-shell` alone for now.** No link is swapped yet. With this attribute, the first `<main>` outside of an island and a `<Suspense>` gets `data-weave-shell-key` and, when the page fits, `data-weave-frame`. On a later `<main>` it does nothing. With `Sessions`, these values differ between sessions. The server writes a line in its log when such a page gets no frame. With `Csp::strict_style_attributes`, such a page of an app with islands has the style rule of the islands. A page without the attribute gets neither attribute. See [ADR 0031](../adr/0031-soft-navigation.md).
- **Tests with `weave-browser-test` can see more.** `eval`, `click`, `press`, `insert_text`, `type_into`, `compose` and `set_files` ask the page again before they return, so the console and the violations are more complete. In Firefox, `wait_for` does this too. So one of these methods can now fail a test: it panics when the page gives no answer to that question for 20 seconds. `click` has a new way to see that the page is drawn, so it also works on a page without text.
- **Some results of a test in Chromium changed.** The console shows `null` and `undefined` (before, that text was empty) and the value of a thrown text. A request with a body that is no text is recorded. `status()` is that of the page, not of a frame. `press("Delete")` removes text, `press` of `Shift`, `Control`, `Alt`, `Meta`, `Insert` and `Delete` sends real key codes, and `set_files` without a file empties the field.
- **More browser tests can run in Firefox.** Requests, the console, violations, `status`, `disable_javascript` and `compose` now work there. `app_manifest` and `installability_errors` need Chromium. See [ADR 0029](../adr/0029-browser-qualification.md).

New in v0.21.0:

- **Files over HTTP in islands.** `Request::put` and `Request::multipart`, and `Response::bytes`, `into_bytes` and `header`. `Request::send_with_progress` reports how much of an upload was sent, and `Write::progress` and `WriteEach::progress` show it. `send_with_progress` uses `XMLHttpRequest`, so a request with it to another origin always needs a CORS preflight (an `OPTIONS` request). See [the section of the README](../../README.md#files-over-http) and [ADR 0030](../adr/0030-files-over-http.md).
- **Surface components that follow a signal.** `weave_surface::live` and `live_tabs` change a component in an island in place, so it keeps its focus. `Event::target_checked` gives the state of a checkbox, a switch or a radio. See [ADR 0032](../adr/0032-signals-in-surface-components.md).
- **A `write` and a `load` no longer panic** when the drop of an old value, error or key ends their scope.

### Surface v0.21.0

Surface moves from v0.20.0 to v0.21.0. An app that names Surface crates in its `Cargo.toml` must give each of them the same revision as Weave. `wasm-bindgen` stays `=0.2.130`. An app that names no Surface crate and uses neither `weave-surface` nor `weave-desktop` has nothing to do here.

Check these points when you use `weave-surface`:

- **Take the style sheet and the script from the same release,** if you serve your own copies. Remove code of your own that did work for the script, such as a call of your close handler after your own write: it can now run twice.
- **A dialog or a modal sheet that gets `open` after the start is now modal.** The page behind it gets dark and is locked. Before, the page stayed bright and usable. To keep the old look, open it with `show()` of the `<dialog>`, and do not write `open`.
- **More of your own writes fire `close`,** so an `on_close` handler now runs in three new cases, after your own write. (a) Your code opens a dialog or a modal sheet by writing `open`, and later closes it by removing `open`. (b) Your code closes a standard sheet. (c) Your code hides the place around an open modal, for example a tab: a dialog, a modal sheet or a modal drawer then closes. A modal drawer is new only in case (c): it was modal when your code wrote it open, and it fired `close` when your code closed it, before this release too. The same is true for a dialog or a modal sheet that a trigger or the server opened.
- **The script follows the other changes of a host too.** A dialog in a hidden place, such as a closed tab, waits until the place is shown, also when the server wrote it open. A dialog inside another one closes with it, and its `on_close` runs, also when the user closes the outer one. When you replace a part inside an element, the element now works with the new part.
- **A table with selectable rows** takes ArrowUp, ArrowDown, Home and End on the checkbox of a row. Before, these keys scrolled the page. Cell focus with `TableOptions::grid` is off by default.
- **The small script has short local names and very long lines.** Its exports and all names that a page can use are the same. It has 112,769 bytes in place of 139,216. To debug, format it in the browser tools. If your build removes the `export` words and runs it as a classic script, its short names at the top level become global and can clash with yours.
- **A constant that contains a `TextFieldCounterOptions` cannot be a pattern** of `match` or `if let` any more, for example a constant of the type or a `Some` of it. A `None` constant still can. Compare with `==`.
- **On `wasm32`, the option structs that can hold a live value are not `Send` or `Sync` any more,** also when you set no live option: those of the button, baseline button, text field, checkbox, switch, radio, select, chip, dialog, navigation drawer, bottom sheet, side sheet and progress indicator. With `WeaveHost`, only `ProgressIndicatorOptions` changes: the others held handlers or views that were not `Send` before. On native they are all still both.
- **A subclass of the exported `SurfaceElement` must avoid the new names** `static parts`, `contentChanged()`, `_replaced()`, `_start()` and `_watchParts()`. `mount` also has a second argument, `again`.
- **`surface_material_html::small::small_js` is gone,** also as `weave_surface::html::small::small_js`. `ELEMENTS_MIN_JS` has the small script.

Check these points in a desktop app:

- **`View::on_composition` is new.** It gives your app the text that an input method composes in a text input.
- **`disclosure_expanded` now works on a menu item.** It gives the item the state "open" or "closed" for assistive technology. Before, it cleared the state.
- **On macOS, with the feature `macos-accessibility` of `surface-platform`,** assistive technology gets `AXExpandedChanged` when an expanded state changes, also for disclosure buttons, menu triggers, submenu rows and selects. The feature is off by default.

An app that runs `surface-platform` in a browser itself: composed text now reaches Surface only with the `input` event.

The full list is in [the release of Surface v0.21.0](https://github.com/chrischeng-c4/surface/releases/tag/v0.21.0). The upgrade page in the files of that tag is not exact about `close`, about `_start()` and `_watchParts()`, and about `macos-accessibility`: the points above are correct.

## Upgrading to v0.20.0

Weave v0.20.0 changes no public API and no behavior of its crates. An app without Surface has nothing to do. Since v0.19.0 only the browser tests of this repo changed: a part of them also runs in Firefox ([ADR 0029](../adr/0029-browser-qualification.md)). This is not yet a statement that an app works in Firefox. For a desktop app, and for an app with `weave-surface`, read [Surface v0.20.0](#surface-v0200).

### Surface v0.20.0

Surface moves from v0.19.0 to v0.20.0. An app that names Surface crates in its `Cargo.toml` must give each of them the same revision as Weave. Rust code needs no change, and `wasm-bindgen` stays `=0.2.130`. The HTML components did not change: in the style sheets only the version line differs, and the script is the same.

Check these points in a desktop app:

- **New glyphs create fewer GPU buffers,** for example with Chinese input. The picture is the same. The renderer keeps a buffer as large as the largest frame needed: a frame with 1000 new glyphs of 56 by 56 pixels leaves about 16 MiB. `Renderer::gpu_buffers_created` now counts this buffer too.
- **A surface that is lost or outdated is configured in the redraw that finds it.** That redraw draws when it gets a drawable. If not, a later redraw draws. While a frame is still in flight, the redraw is put off, but on Windows it waits for the GPU.

An app that runs `surface-platform` in a browser itself: after startup, the host sets the size of the canvas only inside a redraw, together with the frame. When the page sets `width` or `height`, the next redraw puts the size back. `weave-surface` has no canvas in a page, so this does not apply to it.

Surface did not check these changes in a real window, during a live resize, with a real lost or outdated surface, on a real high density display in a browser, in Safari or Firefox, with Vulkan, on Windows, or in a real host app.

The full list is in ["Upgrading to v0.20.0" of Surface](https://github.com/chrischeng-c4/surface/blob/v0.20.0/docs/consuming.md#upgrading-to-v0200).

## Upgrading to v0.19.0

Weave v0.19.0 changes no public API of its crates. A web app without Surface runs as before. For a desktop app, and for an app with `weave-surface`, read [Surface v0.19.0](#surface-v0190). This release adds an example and a guide:

- **An example for loads, writes and timers.** `examples/approvals` is a web app with a list, loads, writes and two accounts. Its tests cover the notice under the pointer, the answers that are unsure, and the loads again.
- **A guide for loads, writes and timers.** The README section "Loading, writing and timers" covers the scope that ends a load, sign-out and another account, a write whose answer matters, and tests.

Not in this release: [issue 151](https://github.com/chrischeng-c4/weave/issues/151). It waits for the maintainer.

### Surface v0.19.0

Surface moves from v0.18.0 to v0.19.0, revision `240ab7d74f5dda8e355f6ce4eb08e779145cf57e`. An app that names Surface crates in its `Cargo.toml` must give each of them this `rev`. Rust code needs no change, and `wasm-bindgen` stays `=0.2.130`.

Check these points in a desktop app:

- **A redraw no longer waits for a late GPU,** or on macOS for a display that has no drawable yet. So the window thread waits much less. The redraw is put off until a frame can be shown, and then draws the newest state. States in between are not drawn. Some waits stay: up to 2 ms for each redraw on macOS, the next image of the window on Windows and Linux, and the setup of the window surface after it was lost, or on Windows for each new size.
- **With `Setup::wake_on_redraw`, a held wake waits for that redraw too.** After 100 ms without a drawable, or while the GPU is late, the wakes run without a frame, at most about 60 times a second. The receivers and the timers, loads and writes of `weave-async` run in the wake, so they can run later than before.
- **A screen reader action right after a change can be rejected** while a redraw is put off, with the feature `macos-accessibility` of Surface.
- **The hooks of a frame can run without a paint.** Surface also lays out the state when it skips a frame, or when input comes during a put-off redraw. Then `animation_frame`, `cell_grid_fit_changed` and `node_geometry_changed` can run, and nothing is drawn. Do not count the calls as frames or as time.
- **The renderer reuses its GPU buffers between frames.** On macOS the host has one more thread, `surface-acquire`.

Surface did not see a late GPU on a real device: only tests show that case. It also did not try the input during a put-off redraw in a real window or with a real input method. It did not try these changes in a real host app, during a live resize, in a hidden or minimized window, with a sleeping display, or on Windows.

Check these points when you use the HTML components of `weave-surface`:

- **The clock face of the time picker is one slider** for the hour or the minute, no longer a list of twelve buttons. Its hand and marks are SVG parts: style them with `stroke` and `fill`. Check your CSS, tests and snapshots of it, and update markup of it that you write yourself.
- **The scroll mode of the time picker has columns** for the hour and the minute, and for AM and PM in the 12 hour form. It is about 180 px higher than before.
- **`ButtonAction::Script`, `SegmentAction::Script` and `MenuItemAction::Script` are new.** They write a `<button type="button">` for a script of the page.
- **The two files are a little larger:** the style sheet has 224 KB in place of 220 KB, and the script 139 KB in place of 132 KB.

The full list is in ["Upgrading to v0.19.0" of Surface](https://github.com/chrischeng-c4/surface/blob/v0.19.0/docs/consuming.md#upgrading-to-v0190).

## Upgrading to v0.18.0

A web app without Surface runs as before. Check these points in a desktop app:

- **The timers, loads and writes now run.** `timeout`, `interval`, `debounce`, `load`, `write` and `write_each` of `weave-async` did nothing in a desktop app without a `Host` of its own. If your code already calls them, their work now takes place. Make a load in `setup`, not in the view function: the view function runs again at each build.
- **Each `WeaveApp` has its own driver.** Remove your own `Host`. The driver of the app takes the place of one that you entered around the app. One that you enter inside `setup` or an action still wins there. `Harness::advance` does not reach its timers.
- **The end of the app drops a write that still runs,** also its answer. The end of a scope does not. If a save must finish, wait for it before the app ends.
- **A panic in a receiver does not stop the others.** The other receivers and the later values of the same `Sender` still run, and then the first panic goes on. Before, those values were lost.
- **`Driver::run` returns a `bool`:** whether it did something.

New in v0.18.0, from [ADR 0028](../adr/0028-loading-and-timers.md) (epic 140):

- **`Harness::advance`** lets the time of an app pass in a test. Install a `weave_async::testing::TestClock` before you make the app. At each due time it wakes and draws the app.
- **For a host of your own:** `Driver::clear` drops what the driver keeps, and `TestClock::current` gives a `ClockHandle` of the newest clock of the thread.

Weave brings no HTTP client for the desktop. A future can wait for anything that takes a `Waker`, for example a channel from a thread. The desktop host has tests with real time, and was not tried in a real window.

### Surface v0.18.0

Surface moves from v0.17.0 to v0.18.0, revision `218d1e879e3c9b74f7db4bdcc1a617cd478884aa`. An app that names Surface crates in its `Cargo.toml` must give each of them this `rev`. Rust code needs no change, and `wasm-bindgen` stays `=0.2.130`. The canvas crates did not change.

Check these points when you use `weave-surface`:

- **`assets_router()` serves the small files of Surface.** The rules and the code are the same, without comments and indentation. The style sheet has 220 KB in place of 263 KB, and the script 132 KB in place of 185 KB. The URLs have the same form with another hash, and `css_href` and `elements_js_href` give them. A page that builds a URL from `COMBINED_CSS_HASH` or `ELEMENTS_JS_HASH` gets a 404: use the two functions. The full files are `html::COMBINED_CSS` and `html::ELEMENTS_JS`.
- **The hour and minute fields of the time picker are the control** when the script runs, and the native time input is hidden to the eye. Check your CSS, tests and snapshots of it, and update markup of it that you write yourself. A picker without a value shows `--` in place of 09:00. An hour that the user empties clears the time. `change` comes only when the time is new. The message for a missing or wrong time is under the fields.
- **Without the script, a time picker shows only the native time input.** Before, the fields, AM and PM and the dial were visible too.

The full list is in ["Upgrading to v0.18.0" of Surface](https://github.com/chrischeng-c4/surface/blob/v0.18.0/docs/consuming.md#upgrading-to-v0180).

## Upgrading to v0.17.0

An app without Surface compiles and runs as before, apart from these three points:

- **`weave` has a module `http`.** In a file with `use weave::*;`, the name `http` can now mean `weave::http` in place of the crate `http`, and the compiler gives an error. Write `::http::StatusCode` for the crate, or import the names of `weave` that you need.
- **The browser aborts a call of a server function when its future is dropped.** Before, the request went on. In a `load` this happens for another key, an `edit` during the request, the time limit and the end of the scope. In a `write` it happens for `cancel` and the time limit, and not for the end of the scope. It also counts for a future that your own code drops. The server can still have run the function.
- **The text of a lost connection of a server function is shorter.** The error is still a `ServerFnError` with the status 500, and its text starts with `network error: `, now also when the connection is lost during the answer. After it comes only the message of the browser, for example `Failed to fetch`. Do not compare the text.

New in v0.17.0, from [ADR 0028](../adr/0028-loading-and-timers.md) (epic 140):

- **`weave::http::Request`.** It sends GET, POST, PATCH or DELETE with JSON from the function of a `load` or a `write`. It puts the base path before a path of the app, and a cancel aborts the request in the browser. `HttpError` keeps the status, the body and `Retry-After`. It does no authentication and never sends twice. It works only in the browser: in a native test, answer with `testing::Calls`.
- **`weave-browser-test`:** `Page::on_path` holds, fails or answers the requests to one path, with each method. `Page::release_requests` sends the held ones and removes the rules of `on_path` and `on_post`. `Page::cancelled` gives the requests that the page aborted. `Page::wait_for_requests` and `Page::wait_for_cancelled` wait for them.

Not in this release: a host for desktop apps. The timers, loads and writes run there only with a `Host` that you write.

### Surface v0.17.0

Surface moves from v0.16.0 to v0.17.0, revision `022a2a5d2c1b9aaa003f8ab7316715b9b06a6041`. An app that names Surface crates in its `Cargo.toml` must give each of them this `rev`. Rust code needs no change, and `wasm-bindgen` stays `=0.2.130`. The canvas crates did not change, so a desktop app sees no difference.

Check these points when you use `weave-surface`:

- **A date picker looks different,** also without a new option. The two inputs of a range on the page are outlined fields in one row, at every width above 360 px. In a narrower window they stack. The days are smaller in a narrow window. The markup did not change.
- **A date picker can have OK, Cancel and an input mode:** `confirm(true)` on `date_picker` and `date_range_picker`. It is off by default. With it, `input` and `change` come when the user presses OK, and not at the press of a day. Its texts are options: set them for a page that is not in English.
- **Search, date pickers and time pickers write a pick with the setter of the browser.** The events and their order are the same. Only a page with a script of its own can notice: a React `onChange` now runs, and a `value` setter that the page put on the input node no longer sees the pick.
- **Take the style sheet and the script from the same release** when you keep your own copies.
- **The two files are larger again:** the style sheet has 263 KB in place of 256 KB, and the script 185 KB in place of 170 KB.

The full list is in ["Upgrading to v0.17.0" of Surface](https://github.com/chrischeng-c4/surface/blob/v0.17.0/docs/consuming.md#upgrading-to-v0170).

## Upgrading to v0.16.0

An app without Surface that does not use the new names compiles and runs as before. An app with `weave-surface`, `weave-desktop` or a Surface crate of its own must also read [Surface v0.16.0](#surface-v0160). Check this point first:

- **Your own items can have the same names.** `weave` now also exports `scope_slot`, `ScopeSlot`, `load`, `write`, `write_each`, `timeout`, `interval`, `debounce`, `Load`, `Write`, `WriteEach`, `Timer`, `Debounce`, `Cancel`, `CancelFlag`, `Failure`, `Driver`, `Host` and the module `testing`. If your app has an item with one of these names, and also imports `weave::*`, your own item wins and nothing breaks. Two glob imports that both have one of these names make an error where the name is used. `weave::*` and `weave_desktop::*` are such a pair: both have a module `testing`. Import the name you mean by its path, for example `use weave::load;`.

New in v0.16.0, from [ADR 0028](../adr/0028-loading-and-timers.md) (epic 140):

- **`scope_slot` and `ScopeSlot`.** A slot holds one scope at a time, below the scope that made the slot. A new scope in the slot ends the one before it.
- **`load` and `Load`.** It gets the value of a key from an async function of your app, with a time limit and a `Cancel` signal. Another key cancels the request of the old one, so a slow answer does not undo a newer one. It stops with the scope that made it.
- **`write` and `Write`.** It sends a change with an async function of your app, one time for each `run`. A second `run` gives `false` while the first is on its way, and Weave never sends a write again by itself. The time limit is 60 seconds, and the server can still have done the change after it. The end of the scope does not cancel a write, but `on_done` does not run then: where the answer matters, make the write in the island and not in a dialog.
- **`write_each` and `WriteEach`.** One write for many things, such as the cards of a list. Different keys run together, and one key runs once at a time.
- **`timeout`, `interval` and `debounce`,** with `Timer` and `Debounce`. They stop with their scope, so an island needs no timer cleanup of its own.
- **`Cancel`, `CancelFlag` and `Failure`.** The signal that the function of a load or a write gets, and the reasons why there is no answer: the time limit passed, or the function failed.
- **`Driver` and `Host`.** The driver runs on every platform, and a host gives it the time. In the browser, the host of the page is there from the start: an island needs no setup. On a server nothing runs and nothing is kept, so the first build must give the same on both sides.
- **`weave::testing`.** For native tests: `TestClock` moves the time, and `Calls` lets the test answer the calls of a `load` or a `write`. A test of the timers, loads and writes of an island needs no browser.
- **A new crate, `weave-async`.** `weave` depends on it and re-exports its names. An app does not need to depend on it.

Not done yet, and not in this release:

- **`weave::http::Request`.** A request type for the app. Use your own client for now.
- **A host for desktop apps.** Weave has none yet. Without a host there is no driver, so `timeout`, `interval`, `debounce`, `load`, `write` and `write_each` do not run in a desktop app: `run` gives `false`. Outside the browser, a driver comes from `testing::TestClock`, or from a `Host` that you write.

### Surface v0.16.0

Surface moves from v0.1.139 to v0.16.0, revision `d298c53c557bfd212c2e15aff321c2f298996a3b`: see [Releases with Surface](#releases-with-surface). An app that names Surface crates in its `Cargo.toml` must give each of them the URL `https://github.com/chrischeng-c4/surface` and this `rev`. Rust code needs no change, and `wasm-bindgen` stays `=0.2.130`. An app without `weave-surface` and without `weave-desktop` has nothing to do here.

The HTML components changed. Check these points when you use `weave-surface`:

- **Take the style sheet and the script from the same release.** `weave-surface` serves both, so this matters only for your own copies and for markup that you write by hand.
- **CSS, tests and snapshots that select parts of a component can need a change.** A dialog has a `div.sm-dialog__content`, a tab has a `span.sm-tabs__content`, a modal drawer is a `<dialog>`, the handle of a bottom sheet is a button, and the header of a date picker has new markup. A symbol with a direction has the class `sm-icon--mirror`.
- **The server writes no `tabindex`** on the items of a list, a menu, a segmented button, a button group, a FAB menu and a search. The script sets the one Tab stop.
- **The page behind an open modal does not scroll.** Check a page with its own scroll container.
- **A sheet, a modal drawer or a date picker that the server renders open becomes modal** when its script runs. Check where the first focus goes.
- **A link with a close attribute** in a dialog, a sheet or a modal drawer now navigates. A destination link in a modal drawer also closes it.
- **A scroll field fires more events.** A click on a row and a step button fire `input` and then `change`. Before, they fired only `change`. A scroll of the column now also selects the value and fires `change`. An app that handles both events runs both handlers.
- **Give a date picker `today` or `display_month`,** the same on the server and in the browser. Without a value and without both, the server shows the month of its UTC clock. `wasm32-unknown-unknown` has no clock and shows December 2026, so from January 2027 the markup of an island differs between the two sides.
- **A date picker marks today and has a year selection,** so a snapshot can change with the day. The `confirm` button and the input mode are not in this release.
- **Look at the disabled parts and at forced colors.** A disabled entry of a FAB menu, search and scroll field now look disabled. The slider shows its value over the handle, and a tooltip stays inside the window.
- **The two files are larger.** The style sheet has 256 KB in place of 220 KB, and the script has 170 KB in place of 109 KB. With gzip that is about 32 KB and 40 KB.

For a desktop app and for an embedded canvas: a swipe with a finger outside a modal or a menu no longer closes it. A tap still does.

The full list is in ["Upgrading to v0.16.0" of Surface](https://github.com/chrischeng-c4/surface/blob/v0.16.0/docs/consuming.md#upgrading-to-v0160).

## Upgrading to v0.15.0

Check these points first: they can need a change in your code or in your deployment. An app without `App::web_app` and `App::version` sends the same bytes as before, unless it has more than one `theme-color`.

- **A route with the path `/manifest.webmanifest`,** of a page or of `App::merge`, makes `App::into_router` panic when the app has `web_app`. Remove the route.
- **A middleware that asks for a login** must let `/manifest.webmanifest` pass. A browser fetches the manifest without cookies, so the login is never sent for it. See [the home screen section of the README](../../README.md#an-app-on-the-home-screen).
- **A middleware that asks for a login** must also let `/_weave/version.txt` pass, or the signal has no answer. The island sends the cookies of the same origin. A login that has expired sends a redirect, and a redirect counts as no answer. See [the new-version section of the README](../../README.md#a-new-version-of-the-app).
- **A `manifest.webmanifest` in `public/` wins** over the manifest that Weave makes. Remove it to use `web_app`.
- **Remove the elements that you wrote by hand** for the manifest, `theme-color` and `apple-touch-icon`, or keep them: an element of your own wins over the one of Weave.
- **`theme-color` elements with different `media`** in one `Head`, or in the `<head>` of the layout, are now all sent. Before, only the last one was. **The `theme-color` elements of a later `Head`** replace all the earlier ones, also when the case of the name differs. Write a light and a dark element together, not in two `Head`s.
- **A static export now stops** for a problem of the icons or the colors of `web_app`. With `version`, it writes `_weave/version.txt`: upload the folder `_weave` with the pages.
- **A CDN that keeps `/_weave/version.txt`** delays the signal. The server sends `cache-control: no-store`.
- **A change of content alone** does not change `Version::build()`. Use `Version::new` for such content.
- **Your own items can have the same names.** If your app has a type `Version` or a function `new_version`, and also imports `weave::*`, your own item wins.

New in v0.15.0: an app can be put on the home screen with its own name and icons ([ADR 0025](../adr/0025-web-app-manifest.md)), and an app can show that a new version is there ([ADR 0026](../adr/0026-new-version-signal.md)). The home screen is described in [the home screen section of the README](../../README.md#an-app-on-the-home-screen), and the new-version signal in [the new-version section of the README](../../README.md#a-new-version-of-the-app).

Known limits:

- **Firefox, Safari, Windows, a real iPhone and an Android phone were not tested.** The browser checks used headless Chromium only. Nobody has checked the look of the icons on a phone.
- **The new-version signal was not tested on a slow real deployment or behind a CDN.** The browser tests use a test clock and answers that the test chooses.
- **The signal says "another version", not "a newer one".** After a rollback it is `true` on the pages of the version that was rolled back. A slow roll-out that runs two versions can make it `true` before the roll-out ends.

Surface is unchanged: v0.1.139 from `https://github.com/chrischeng-c4/surface`, revision `905d876d4531fa86897ed37e33eb602aadc3a5f5`, as in v0.14.0.

## Upgrading to v0.14.0

`<For>` changed. An app that uses it does not compile until you make this change.

- **`children` gets a `ReadSignal<T>`, not a `T`.** `children=|row: Row|` becomes `children=|row: ReadSignal<Row>|`, and `Row` needs `PartialEq`. Read a field inside a closure: `{move || row.with(|row| row.title.clone())}`. For a list of strings, `<li>{item}</li>` still works.
- **A read in the body of `children` is not reactive.** `let title = row.get().title;` keeps the first value. Put the read in a closure.
- **Effects wait while a `with` or an `update` runs.** A write inside `signal.with(…)` or inside the closure of `update` no longer runs effects at once: they run when the closure ends. Memos still update at once inside `with`. A direct write of the signal that the `with` reads still panics.
- **The signal of an item ends with the item.** Do not read it after an `await` or in a timer; copy what you need before.
- **An item now shows its new value.** Before, a new value under the same key was dropped. If your app built the whole list again to show it, you can use `<For>` alone. See [lists](../../README.md#lists).

Known limits:

- **Firefox, Safari and Windows were not tested.** The browser checks used Chromium only.
- **Input methods were only simulated in Chrome,** with its DevTools protocol. No real input method was used.
- **An item that moves without the focus can lose its scroll position and the text that the user selected in it.** An `<iframe>` in such an item loads again. The focused item never moves. See [ADR 0024](../adr/0024-keyed-list-items.md).
- **A write to the list from a cleanup of a removed item, or from the first run of the effect of a new item, is ignored.** A running effect is not queued again.

Surface is unchanged: v0.1.139 from `https://github.com/chrischeng-c4/surface`, revision `905d876d4531fa86897ed37e33eb602aadc3a5f5`, as in v0.13.0.

## Upgrading to v0.13.0

No code change is needed in most apps. An app keeps its plain names until it calls `asset`, and has no component styles until it calls `styles!`. Check these points first: they can need a change in your code or in your deployment.

- **The scripts of `<Suspense>` and of enhanced forms changed, so their hashes changed.** Weave writes the hashes into the policy that it sets. A page that sets `content-security-policy` itself gets no policy of weave, so its own rules must allow these scripts. Take the hashes from the policy that this release writes, not from an older copy. See [Security](../../README.md#security).
- **A proxy or a CDN** can keep the hashed names for a year. It must keep the `cache-control` of the answer: `immutable` for the hash of the current content, `no-cache` for another hash. See [static hosts](#static-hosts).
- **Your own items can have the same names.** If your app has a function `asset`, a type `Asset`, a macro `styles`, or a type `Class`, `ClassList`, `IntoClass` or `StyleSheet`, and also imports `weave::*`, your own item wins. Check that the code still uses the item you mean.
- **A file with a hashed-looking name.** A real file such as `x.0123456789abcdef.css` in `public/` is sent as before.

New in v0.13.0:

- **Content hashes for the files of `public/`.** `asset` and `PageRequest::asset` name a file by its content, and the server lets a browser keep it. See [cached static files](../../README.md#cached-static-files) and [ADR 0022](../adr/0022-hashed-static-files.md).
- **Styles per component.** `weave::styles!` gives a component its own CSS file, and a page sends only the files that it uses. See [component styles](../../README.md#component-styles) and [ADR 0023](../adr/0023-component-styles.md).

Known limits:

- **Firefox and Safari were not tested.** The browser checks used Chromium only. Windows was not tested either, and CI runs on Linux only.
- **Outside Unix, a changed file can keep its old hash.** Without an inode and a change time, a file that changes to other content with the same size and modification time keeps its hash in the pages until the server starts again. See [ADR 0022](../adr/0022-hashed-static-files.md).
- **A browser without constructable style sheets shows the content of a late part, but not its styles.** Without JavaScript, a late part of `<Suspense>` is shown without the styles that the first part did not have. See [ADR 0023](../adr/0023-component-styles.md).
- **A request for a hashed name reads and hashes the file each time.** Put a cache in front of the server for large files that many clients ask for.
- **A class cannot be a prop of an island,** because it has no JSON form. There is no order between the styles of two components.

Surface is unchanged: v0.1.139 from `https://github.com/chrischeng-c4/surface`, revision `905d876d4531fa86897ed37e33eb602aadc3a5f5`, as in v0.12.0.

## Upgrading to v0.12.0

No code change is needed in most apps. Check these points first: they can need a change in your code or in your deployment.

- **Your own items can have the same names.** If your app has a type or a function with the name `StaticSite` or `ExportError`, and also imports `weave::*`, your own item wins. Check that the code still uses the item you mean.
- **Do not set `WEAVE_STATIC_DIR` in production.** With this variable set, `weave::serve` writes files and returns, and does not listen. The server then stops at once. `weave build --static` sets it for its own run only.

New in v0.12.0:

- **Static site generation.** `weave build --static` writes the pages as files for a static host. `App::static_site`, `StaticSite` and `App::export` are the parts of the library. See [static hosts](#static-hosts) and [ADR 0021](../adr/0021-static-site-generation.md).

Known limits:

- **The pages are made once, at the build.** A page is made without cookies, a query or a signed-in user, and it changes only with the next build.
- **Server features do not work in a static site:** server functions, actions, event streams and sessions. Middleware runs once, at the build. Exclude the pages that need these.
- **Some headers must be set at the host.** A file cannot set a response header. See the table in [static hosts](#static-hosts).
- **Windows was not tested.** The CLI tests of the static output run on Unix only.
- **Firefox and Safari were not tested.** The browser checks used Chromium only.
- **Not in this release:** ISR, a rebuild of only the pages that changed, redirects as files, configuration files for one host, and a preview server.

Surface is unchanged: v0.1.139, revision `905d876d4531fa86897ed37e33eb602aadc3a5f5`, as in v0.11.0.

## Upgrading to v0.11.0

No code change is needed in your Rust code. Check these points first: they can need a change in your deployment or in your code.

- **Make and store a key before you deploy** an app that calls `SigningKey::from_env`. When the variable is missing, `from_env` returns an error. See [the key of the sessions](#the-key-of-the-sessions).
- **Your own items can have the same names.** If your app has a type or a function with the name `Sessions`, `SigningKey`, `SessionError` or `KeyError`, and also imports `weave::*`, your own item wins. Check that the code still uses the item you mean.
- **A shared cache.** Pages of a signed-in user, and pages with a signed cookie, have `cache-control: no-store`. A proxy or CDN must not be set to ignore it.

New in v0.11.0:

- **Signed cookies and sessions.** `App::sessions` turns them on; they are off until the app calls it. The format and the rules are in [ADR 0020](../adr/0020-sessions-and-signed-cookies.md).

Known limits:

- **The session is not encrypted.** The user can read it, so do not put a secret in it.
- **A copy of the cookie works until it expires,** also after the user signs out. An app that must end a session at once keeps an ID in the session and looks it up.
- **The expiry does not move.** A session lives 7 days from its start, or for `Sessions::max_age`. It does not slide.
- **A server function cannot start or end a session.** Use an action.
- **Safari and Firefox were not tested.** The cookie behavior was checked with Chromium only.

Surface is unchanged: v0.1.139, revision `905d876d4531fa86897ed37e33eb602aadc3a5f5`, as in v0.10.0.

## Upgrading to v0.10.0

No code change is needed in your Rust code. Check these points first: they can need a change in `Cargo.toml`, in your proxy or in your policy.

- **Surface is at v0.1.139, revision `905d876d4531fa86897ed37e33eb602aadc3a5f5`.** Up to v0.9.0 it was `c9575561faa8a060fd86f18a300017014b6db0aa`. Weave uses this revision for all six Surface crates. An app that names Surface crates in its `Cargo.toml` must give each of them the same Git URL (`https://github.com/chrischeng-c4/surface`) and the same `rev`. Copy the values from the Weave manifest at this release. Two revisions in one app build two copies of Surface, and their types do not match.
- **`weave dev` no longer stops loading pages.** With HTTP/1.1, the seventh page that you opened one after the other did not load, because each page that the browser kept still held the connection of the reload script. The reload script now closes it and connects again when you go back ([ADR 0002](../adr/0002-dev-reload.md), decision 9). Production does not change. The hash of the reload script in the policy of `Csp` changes with it, and Weave writes it for you. A page that sets its own `content-security-policy` header in development must allow the new hash in `script-src`.
- **A proxy that buffers responses holds the events back.** For nginx, set `proxy_buffering off` for the routes of event streams.
- **Your own items can have the same names.** If your app has a function or a type of its own with the name `event_source`, `EventSource`, `SourceEvent` or `SourceState`, and also imports `weave::*`, your own item wins. Check that the code still uses the item you mean.

New in v0.10.0:

- **`event_source` shows events of the server in an island** ([ADR 0019](../adr/0019-server-sent-events.md)).
- **A platform can end a long request.** The browser then connects again. Send an `id` with each event, so that the server can continue where it was.
- **A desktop node can learn about modifier keys without pointer movement.** The host reports each change of the modifier keys, also while the pointer stays still. A node that needs them sets `View::on_modifiers_change` (Surface, v0.1.139). Its handler gets the pointer position, the bounds of the node and the held keys, and returns an `Action` or nothing. The host calls `Runtime::dispatch_modifiers` on each change. An app that does not set the handler does not change.
- **Text with mixed directions has the right glyph order and source ranges** (Surface, v0.1.139).

Known limits:

- **Weave does not connect again after `Closed`.** Call `reopen()` when the app decides so.
- **A new connection has no `Last-Event-ID`.** This is so after `reopen()` and after a page comes back from the back/forward cache. Keep the last `event.id()` in the app, or let the server send the current state first.
- **HTTP/1.1 limits the connections.** A browser opens about six connections to one host, over all tabs. Use HTTP/2 at the proxy.
- **Not in this release:** WebSocket, sending data to the server over the connection, a broadcast helper on the server, and one shared connection for all tabs.

## Upgrading to v0.9.0

No code change is needed, unless your code has a `match` on `View` or a component with the name `Suspense`. The reasons and the rules are in [ADR 0018](../adr/0018-streaming-suspense.md).

- **The form script changed, so its hash changed.** Weave writes the hash into the policy that it sets. A page that sets its own `content-security-policy` header must allow the hash of the new form script in `script-src`. Do not copy a value from an older release.
- **`View` has one more variant, `View::Suspense`.** It exists on the server only. A `match` on `View` without a `_` arm needs a new arm.
- **A component of your own with the name `Suspense` fails to compile** when its tag has no `error` argument, with the message that its props have no field `error`. `view!` adds that argument to each tag `<Suspense>`. Write the tag with its path, for example `<components::Suspense/>`, or give the component another name.
- **A reverse proxy that buffers responses blocks streaming.** The page then arrives in one piece when the last part is ready. This matters only for a page with `<Suspense>`. For nginx, set `proxy_buffering off` for such pages. Check a CDN the same way.

New in v0.9.0:

- **`<Suspense>` streams a slow part of a page.** `App::streaming(false)` turns the streaming off.

Known limits:

- **A late boundary runs outside `App::middleware`.** A task-local value or a tracing span does not reach it. Read the value in the page function and move it into the future.
- **An error in a late part cannot change the status.** The status of a streamed page is the one of the page function, so a search engine sees 200.
- **A screen reader does not announce a late part.** There is no live region. Add one where the app needs it.
- **A form that JavaScript sends waits for the whole answer,** so its parts do not show one by one.
- **A late inline `<script>` or `<style>` can be blocked by `Csp`.** It is allowed only when the first part has the same text. The server reports it.
- **Not in this release:** loading data in islands, streaming in the order of the document, and preload hints.

The Surface URL and revision did not change in v0.9.0. Keep the values you have from v0.8.0 in your `Cargo.toml`.

## Upgrading to v0.8.0

`weave build` puts the browser package into a folder with a hash of its content. The changes that can need a step come first. The reasons and the rest are in [ADR 0017](../adr/0017-hashed-browser-package.md).

- **Deploy the whole package folder.** It holds `weave-manifest.json` and the hash folder beside it. A step that copies only `<app>.js` and `<app>_bg.wasm`, for example in a `Dockerfile`, finds no such files now. Copy the folder:

  ```dockerfile
  COPY --from=build /app/target/weave/<app>/pkg /srv/pkg
  ```

- **A direct reference to `/_weave/<app>.js` or `/_weave/<app>_bg.wasm` gives 404.** The files are now in `/_weave/<hash>/`. Weave writes the loader script of the islands itself, so most apps have no such reference. Remove your own loader. An app that needs the plain names can run `cargo build` and wasm-bindgen itself, without a manifest.
- **Do not build into the folder of a running server.** A second build removes the files that the server uses, and its pages then get 404 for the package. Deploy into a new folder, or start the server again after each build. See [the consequences in ADR 0017](../adr/0017-hashed-browser-package.md#consequences).
- **Known limit with `Csp`.** A page that has no island yet, and gets its first one from the answer to an enhanced form after the new version is deployed, blocks the new loader script. Its policy has the hash of the old one. The HTML is there, the islands do not react, and a reload fixes it. Weave does not reload the page by itself.
- **A proxy or a CDN can keep the files of a hash folder.** They have `cache-control: public, max-age=31536000, immutable`. Do not set another value for `/_weave/` at the proxy.

New in v0.8.0:

- **`weave build` names the browser package by its content.** Its files are kept for a year by the browser, and `weave dev` keeps the plain names.
- **`weave build --release` makes the WebAssembly file smaller** with `wasm-opt`, when it is in `PATH`. `--wasm-opt auto|off|require` sets what happens when it is missing. For `require`, install [binaryen](https://github.com/WebAssembly/binaryen) where the release is built.
- **One build at a time writes into a package folder.** A second build says on the standard error stream that it waits.

The Surface URL and revision did not change in v0.8.0. Keep the values you have from v0.7.0 in your `Cargo.toml`.

## Upgrading to v0.7.0

Most apps need no code change. Check these points first, then read the new features. See [ADR 0011](../adr/0011-server-functions-and-progressive-forms.md) and [ADR 0016](../adr/0016-file-uploads.md).

- **A multipart form is now enhanced.** The form script sends it with `fetch` and expects HTML, also when it posts to another route of your app, for example a route of `App::merge`. Put `data-weave-reload` on the form to keep the full page load.
- **A download or another answer that is not HTML.** For an enhanced multipart form, the script then loads that address again with GET, so the answer to the post is lost. Put `data-weave-reload` on such a form.
- **The script gives up after 60 seconds.** Also put `data-weave-reload` on a form whose upload can take longer.
- **The form script changed, so its hash changed.** Weave writes the hash into the policy that it sets. A page that sets its own `content-security-policy` header must allow the hash of the new form script in `script-src`. The hash is the SHA-256 of the script text on a page with an enhanced form. Do not copy a value from an older release.
- **A urlencoded form has at most 10,000 fields.** More give 413.
- **The script now follows the pressed button.** `formaction`, `formmethod`, `formenctype` and `formtarget` win over the form. Up to v0.6.0 the script did not read them.
- **The address follows an enhanced post.** When a form or a button posts to another route and the answer has no redirect, the address is now that route, as without JavaScript. Up to v0.6.0 the old address stayed. A form without an `action` in that answer then posts to the new route. Back and forward load an address with GET, so redirect with 303 after a post to a route that has no GET. See [ADR 0011](../adr/0011-server-functions-and-progressive-forms.md), decision 15.
- **A urlencoded form with a file input now sends the file name with JavaScript on**, as it does with JavaScript off.

New in v0.7.0:

- **Each action takes `multipart/form-data`.** Up to v0.6.0 it answered 415. A route with its own answer for uploads in `App::merge` does not change.
- **`PageRequest::file` and `PageRequest::files` give the uploaded files.** An `UploadedFile` gives `file_name()`, `content_type()` and `bytes()`. `form` and `form_all` still give only text fields.
- **`App::file_limit` and `App::part_limit` limit an upload.** `file_limit` limits one file, and it has no limit at the start. `part_limit` limits the files and fields of one form, and it is 1000 at the start. Over a limit gives 413. The body is held in memory and counts against `App::body_limit` (1 MiB at the start), so raise it for large files. A longer upload also needs a longer `App::timeout`. See [ADR 0016](../adr/0016-file-uploads.md) for the rest.

The Surface URL and revision did not change in v0.7.0. Keep the values you have from v0.6.0 in your `Cargo.toml`.

## Upgrading to v0.6.0

No code change is needed for an app that uses v0.5.0, unless it turns on strict
style attributes.

- **Each `og:locale:alternate` that an app writes is kept.** Up to v0.5.0, when a
  layout and a page each wrote one, the later one replaced the other. Now each
  language is in the `<head>` once. The same language written twice is still one
  element. Check the `<head>` of a page that has more than one language.
- **Strict style attributes are new and opt-in.** `Csp::strict_style_attributes()`
  is off at the start, so nothing changes until an app calls it. Before you turn
  it on, check these four things. Start with `report_only()`, which sends
  `content-security-policy-report-only`: the browser reports what it would block
  and blocks nothing.
  1. Your views have no `style` attribute, and an island does not set one with
     `set_attribute("style", …)`. The browser blocks them under this policy, also
     after hydration. Use a class. A value that changes can use `element.style`,
     which the policy does not check.
  2. No rule of yours sets `display` on `weave-island` with more force than a
     type selector. A selector such as `main > weave-island` or `.list > *` now
     wins over the layout rule. Up to v0.5.0 the inline style won.
  3. A page that sets its own `content-security-policy` header gets no policy from
     Weave. Its `style-src` must allow
     `'sha256-HRUlEah+WO24tCq6flniPOhslQ9xIYMWX2jPA0ZVOtI='`.
  4. A second policy, from a reverse proxy, an Axum layer or the host, also
     applies, and each one must allow the page. To keep `frame-ancestors 'none'`
     at the proxy, send only that directive.

The Surface URL and revision did not change in v0.6.0. Keep the values you have
from v0.5.0 in your `Cargo.toml`.

## Upgrading to v0.5.0

For an app that uses v0.4.0, these changes apply to `weave-firebase`. They
only matter when the key server of Google is slow or cannot be reached. No
change of the code is needed. See [ADR 0015](../adr/0015-firebase-auth.md),
decisions 8 to 9.

- **A token with a known key waits at most 2 seconds** for a new key set when
  the key server is slow. Up to v0.4.0 it waited up to 10 seconds.
- **A token whose key is not known waits at most 11 seconds.** This is the case
  when no usable key set is known, or the key of the token is not in it. Then
  the token is refused.
- **App Check has a limit for old keys, as Firebase Auth has.** When the server
  cannot reach the key server of App Check for more than 24 hours, App Check
  refuses each request with the status 401. Up to v0.4.0, the server kept the
  old keys without an end. Check that the server can reach
  `https://firebaseappcheck.googleapis.com` over HTTPS. The reason of each failed
  fetch goes to the standard error stream.
- **On a platform that limits the CPU after a response,** keep the CPU on for
  the server when this matters. Cloud Run with request-based billing is an
  example. A request for the keys that takes more than 2 seconds can stay
  unfinished after the responses. Then the old keys stay in use up to their
  limit, and a valid token with a new key can be refused. Cloud Run with
  instance-based billing keeps the CPU on. This applies to App Check and to
  Firebase Auth.

The Surface URL and revision did not change in v0.5.0. Keep the values of
v0.4.0 in your `Cargo.toml`.

## Upgrading to v0.4.0

For an app that uses v0.3.0, do these steps in its `Cargo.toml`.

1. Surface moved to `https://github.com/chrischeng-c4/surface`. For each
   direct Surface dependency (`surface`, `surface-app`, `surface-material`,
   `surface-material-html`, `surface-material-tokens` and `surface-platform`),
   set the Git URL to that address and the `rev` to
   `c9575561faa8a060fd86f18a300017014b6db0aa`. All of them must have the same
   URL and `rev`. Copy the values from the [Weave manifest](../../Cargo.toml)
   at v0.4.0.
2. If the app takes Weave from Git, use `https://github.com/chrischeng-c4/weave`
   as its URL.
3. Rebuild the server and the browser package together, as in the upgrade to
   v0.3.0 below.

New in v0.4.0: `FirebaseAuth` in `weave-firebase` checks Firebase Auth ID
tokens on the server. It is optional. See the
[Firebase section of the README](../../README.md#firebase) and
[ADR 0015](../adr/0015-firebase-auth.md).

The server now fetches the App Check keys with stricter limits. It fetches
them only over HTTPS, it does not follow redirects, and it refuses an answer
larger than 64 KiB. When a fetch fails, the server keeps the key it already
has. Without a key, the token is refused, and the reason goes to the
standard error stream.

## Upgrading to v0.3.0

Use the Surface v0.1.138 revision in this workspace's `Cargo.toml` for
every direct Surface dependency. Rebuild the server and the browser
package together so the HTML uses the matching hashed asset URLs.

Enhanced form submissions can update pages with islands in place. A swap
remounts the islands it replaces. Islands outside the replaced region
keep their state. Use `data-weave-reload` on forms that need full navigation,
redirect to a different origin or can take longer than 60 seconds.
See [the form lifecycle](../adr/0011-server-functions-and-progressive-forms.md).

Desktop applications can use the animation frame hook to request a new
view. Keep the stable IDs of interactive controls across frames so a held
Space key activates the current binding on release. Moving focus away
cancels the pending activation.

## Surface consumer check

Run `python3 scripts/check-downstream.py` from the Weave root with the
Wasm target installed. CI runs it in the Wasm job. It creates a temporary
Cargo workspace and resolves a fresh lockfile. Only `weave` and
`weave-surface` come from this checkout. It checks the Surface Git sources,
compiles a date picker, and serves the matching CSS and custom elements
under `/ops/demo`. The browser build uses the `html` feature alone.
Both web builds reject desktop and GPU dependencies.

To reproduce a release, pin Weave by its Git revision. For direct Surface
dependencies, copy the exact Git URL and revision from the
[Weave manifest](../../Cargo.toml) at that commit. Use `weave-surface/ssr`
for the server, `weave-surface/html` for Wasm and
`default-features = false, features = ["desktop"]` for a desktop-only client.

## Releases with Surface

Since v0.16.0, Weave and Surface release together and have the same version number (decision of the maintainer, 2026-12-22, recorded in [issue 22](https://github.com/chrischeng-c4/weave/issues/22)).

- A release can follow one merged issue or one Surface component. A side with no change tags too, and its GitHub release says "No changes, same as v0.N-1.0", with the number before.
- Surface tags `v0.N.0` first.
- Weave then sets every Surface crate in the root `Cargo.toml` to the revision of that tag: one revision everywhere. The lock file changes only for Surface and the workspace versions.
- Weave adds what an app needs to know from `docs/consuming.md` of Surface to "Upgrading to v0.N.0", runs all the checks of `AGENTS.md` and `scripts/check-lighthouse.py`, and then tags `v0.N.0`.
- A check that fails with the new Surface stops the release. Fix the cause. Do not weaken a test. Only the maintainer decides to raise a limit of the Lighthouse check, and the pull request gives the reason.
- Until v1.0.0, the console of each repo sets the tags. The tag v1.0.0 stays with the maintainer.

## Native coverage

CI runs the workspace tests (`cargo test --workspace --locked`) and has no
coverage threshold. The `test: workspace` job does not measure coverage.

The compiler maps executable lines. One visit counts even when the other
outcome of a decision is missing.

The required `gate` job checks that `test-workspace` succeeded. The default
workspace features cover native code. Browser-only DOM code, JavaScript
and Wasm behavior need the separate browser job.

To measure native coverage locally (optional, not run in CI) with Rust 1.99.1
and `cargo-llvm-cov` 0.9.4, use these commands from the workspace root.

```sh
export CARGO_TARGET_DIR=/tmp/cargo-target/weave
rustup component add llvm-tools-preview --toolchain 1.99.1
cargo llvm-cov --workspace --locked
```

### Checking behavior across state changes

For [#28](https://github.com/chrischeng-c4/weave/issues/28), exercise both
outcomes using the same handler or controller when the input can vary at
runtime. Check the observable result after each change. For a desktop
view this includes the installed tree, focus and the action count. For
server rendering it includes the response status, body and headers.

## Environment variables

| Variable | Meaning | Default |
|---|---|---|
| `WEAVE_ADDR` | The address the server listens on. | `127.0.0.1:3000` |
| `WEAVE_PKG_DIR` | The folder with the `.wasm` file and its loader. | `pkg` |
| `WEAVE_PUBLIC_DIR` | The folder with the static files of the app. | `public` |
| `WEAVE_BROWSER` | Only for the browser tests: which browser runs them, `chromium`, `firefox` or `safari`. Another value is an error. `safari` needs `CI`. | `chromium` |
| `WEAVE_CHROMIUM` | Only for the browser tests: the browser program. | an installed Chromium or Google Chrome |
| `WEAVE_FIREFOX` | Only for the browser tests: the program of Firefox. | an installed Firefox |
| `WEAVE_SAFARIDRIVER` | Only for the browser tests: the program of safaridriver. | `/usr/bin/safaridriver` |
| `WEAVE_BROWSER_LIMIT` | Only for the browser tests: how many tests on the computer can have a browser at the same time. | a quarter of the cores, at least 2 |
| `WEAVE_STATIC_DIR` | `weave::serve` writes the static files into this folder and returns. `weave build --static` sets it. | not set |
| `WEAVE_STATIC_START_SECS` | How long `weave build --static` waits for the export to start. | `60` |
| `WEAVE_STATIC_END_SECS` | How long `weave build --static` waits for the server to end after the export. | `30` |
| `WEAVE_DEV_BUILD` | The build number of `weave dev`. It turns on the reload script. | not set |
