# Architecture

Weave renders pages on the server. Only islands run in the browser.
[ADR 0001](adr/0001-ssr-islands.md) gives the reasons. [ADR 0002](adr/0002-dev-reload.md) gives the design of the reload in `weave dev`.

## Crates

| Crate | Responsibility |
|---|---|
| `weave` | The crate an app depends on. It re-exports the other crates and holds the server: `App` (including `base_path`, `base_path_nested`, `server_fn`, `enhance_forms`), `PageRequest`, `PageResult`, `ServerFnError`, `ServerFnRoute`, `serve`, `event_source` for islands ([ADR 0019](adr/0019-server-sent-events.md)), `Version` and `new_version` for the signal of a new version ([ADR 0026](adr/0026-new-version-signal.md)), the SEO types `Site`, `Metadata`, `Sitemap`, `SitemapIndex` and `Robots`, the function `escape_json_ld`, `Security` and `Csp`, `Cookie`, and `Sessions` and `SigningKey` for signed cookies ([ADR 0020](adr/0020-sessions-and-signed-cookies.md)). |
| `weave-view` | The `View` tree (including `Show`, `For` and `Suspense`), HTML escaping, `render`, and the values of component styles (`Class`, `StyleSheet`). For `wasm32` it performs true hydration on server-rendered DOM nodes and mounts islands. |
| `weave-reactive` | Signals, memos, effects, panic-safe nested `batch`, scopes, scope slots, `detached` and cross-island `shared_signal`. It has no dependency and runs on one thread; `ReadSignal` and `WriteSignal` are `!Send + !Sync`. |
| `weave-async` | The driver of timers and futures of one thread, `timeout`, `interval`, `debounce`, `load`, `write`, `write_each`, `Cancel`, the host of the browser, the test clock and `Calls` ([ADR 0028](adr/0028-loading-and-timers.md)). Of the other crates of Weave it depends only on `weave-reactive`, and `weave` re-exports it. The host for the desktop is in `weave-desktop` ([The driver on the desktop](#the-driver-on-the-desktop)). See [Timers](#timers), [Loads](#loads) and [Writes](#writes). |
| `weave-macros` | The macros `view!`, `#[component]`, `#[island]`, `#[server]` and `styles!`. `styles!` reads a CSS file with `cssparser` and gives each class a name with a suffix ([ADR 0023](adr/0023-component-styles.md)). |
| `weave-build` | The library for an app's `build.rs`. It reads `src/routes`, `src/islands`, `src/server` and `#[server]` items and writes `weave_app.rs`. |
| `weave-firebase` | Firebase for an app: the script for Google Analytics and App Check, the check of App Check tokens and of Firebase Auth ID tokens ([ADR 0015](adr/0015-firebase-auth.md)) on axum routes, and the token for islands. An app adds it by itself. |
| `weave-surface` | Dual-track Material Design 3 (M3 Expressive) bridge to Surface across all 40 component families. Default `html` feature bridges `surface-material-html` (`WeaveHost`, `to_view`, 40-family builders, `live` for [signals in the options](#surface-components-that-follow-a-signal), Density `0..-3`, Motion attributes, `base_path`-aware `<SurfaceStyles>`/`<SurfaceScripts>`/`theme_style`, and `ssr` `assets_router()` under `/_surface/`) with zero Canvas/Taffy/wgpu dependencies. Optional `desktop` feature (`weave_surface::desktop`) bridges `surface-material` + `weave-desktop` + `weave-reactive` with `DesktopTheme` and stateful UX controllers (`MenuState`, `ContextMenuState`, `SegmentedControl`, `BannerView`, `TooltipState`, `SnackbarQueue`, `SearchState`). See [ADR 0013](adr/0013-weave-surface-bridge.md), [ADR 0014](adr/0014-weave-surface-dual-track-md3.md) and [ADR 0032](adr/0032-signals-in-surface-components.md). |
| `weave-cli` | The `weave` program: `weave build` and `weave dev`, with the file watch. |
| `weave-desktop` | Experimental. The bridge from signals to the views of the [Surface](https://github.com/chrischeng-c4/surface) component library, for a native app. See [Desktop apps](#desktop-apps). |
| `weave-browser-test` | Only for tests, not published. It serves a router on a local port and drives a headless Chromium through the DevTools protocol, a headless Firefox through WebDriver BiDi, or, in CI only, Safari through safaridriver. See [Browser tests](#browser-tests). |

## Rendering paths

The diagrams show data flow in the examples. Run `sh scripts/check-renderers.sh`
to check the required and forbidden normal dependencies of each path.
The macOS example check reads its target graph even on Linux. It does
not build a window or exercise a GPU.
A workspace build enables both sets of features at once.
The [downstream check](operations/README.md#surface-consumer-check)
resolves the Surface bridge outside that workspace.

### Server and browser

```mermaid
flowchart LR
    A[App and page handler] --> V[weave-view]
    H[surface-material-html] --> B[weave-surface html]
    B --> V
    V --> S[Server HTML]
    S --> D[Light DOM and CSS]
    I[Wasm islands] -->|hydrate and update| D
    J[Custom elements] -->|enhance controls| D
```

The server converts the HTML nodes to a Weave view. Browser islands
hydrate those nodes and update affected parts as individual signals change.
The browser controls layout, rasterization and compositing. The HTML path
needs no Taffy, native Surface runtime or wgpu dependency.
`weave` depends on `weave-view`, `weave-reactive` and `weave-async`. The optional Firebase
and Surface adapters depend on the view layer. Apps opt into each adapter.

In `crates/weave/src/app`, `router.rs` assembles middleware and routes,
`request.rs` enforces limits and validates POSTs, `api.rs` puts the rules
around the routes of `App::api`, and `response.rs`
executes pages and applies layouts, redirects and error handling.
In `crates/weave-view/src`, `dom.rs` owns mounts and cleanup.
`dom/hydration.rs` checks existing nodes. `dom/build.rs` creates new nodes
and binds listeners. `dom/show.rs` and `dom/keyed.rs` manage branch and
keyed item lifetimes.

### Desktop

```mermaid
flowchart LR
    Q[Action or wake] --> R[weave-reactive batch]
    R --> V[WeaveApp view]
    M[weave-surface desktop] --> V
    V --> A[surface-app Runtime]
    A --> D[MicroDom and display list]
    D --> G[surface-wgpu]
    G --> H[Native window]
```

`weave-desktop` depends on `weave-reactive`, `weave-async`, `surface` and `surface-app`.
An app chooses the host. `weave-surface` adds Material controllers only
when the desktop feature is enabled. Both renderers share design tokens.
The DOM tree and the native MicroDom have separate representations.
Surface also offers a WebGPU canvas host independent of this HTML adapter.

## Layout of an app

```
my-app/
  Cargo.toml              crate-type = ["cdylib", "rlib"]; features `ssr` (default) and `hydrate`
  build.rs                weave_build::generate();
  src/lib.rs              weave::app!();
  src/main.rs             weave::serve(my_app::app()).await
  src/routes/_layout.rs   pub fn layout(page: View) -> View  (or: page: View, req: &PageRequest)
  src/routes/_404.rs      pub async fn page(req: PageRequest) -> View            → status 404
  src/routes/_error.rs    pub async fn page(req: PageRequest) -> View            → status 500
  src/routes/index.rs     pub async fn page(req: PageRequest) -> PageResult      → /
  src/routes/blog/[slug].rs                                                      → /blog/{slug}
  src/routes/docs/_layout.rs   the layout of the pages below /docs
  src/routes/docs/[...path].rs                                                   → /docs/{*path}
  src/islands/counter.rs  #[island] pub fn Counter(initial: i32) -> View
  public/style.css                                                               → /style.css
```

The examples are `examples/hello` (the smallest app), `examples/lib-name` (a library whose `[lib] name` is not the package name), `examples/guide` (layouts in folders, a catch-all route, static files, the special pages and a component), `examples/todos` (progressive forms and `#[server]` functions), `examples/approvals` (`load`, `write`, `write_each`, a timer and two accounts, with a small backend of `App::api`), `examples/console` (soft navigation: one shell with a menu and an event stream, three routes and a sign-in page with sessions), `examples/firebase` (`weave-firebase`), `examples/qualify` (the pages that the tests in every browser and a person with a phone check, [ADR 0029](adr/0029-browser-qualification.md)), `examples/events` (only the browser tests of `event_source`, of component styles and of signals in Surface components), and `examples/surface-showcase` (`weave-surface` `html`/`ssr` track with `/feedback` zero-JS acceptance page, `/console`, all 40 MD3 families, live Density `0..-3` and M3 Expressive/Standard motion switchers, and Chromium E2E UX tests). The integration tests of `weave` send requests to `hello`, `guide`, and `todos`.

## Build time

1. `build.rs` calls `weave_build::generate()`.
2. It writes `$OUT_DIR/weave_app.rs` with these items:
   - `mod routes`, only for feature `ssr`, with one module for each route file;
   - `mod islands`, with one module for each island file;
   - `mod server`, when `src/server/` exists, with modules holding `#[server]` functions;
   - `ISLANDS`, the table from island name to the function that builds it from JSON;
   - `fn app()`, only for feature `ssr`. It registers the root layout (`App::layout_with`), the 404 page, the error page, each route (`App::page_with`, with its `action` when present), and every discovered `#[server]` function via `App::server_fn`.
     Each route gets the list of its layouts, from the root folder to its own folder; each layout can be `fn(View) -> View` or `fn(View, &PageRequest) -> View` ([ADR 0040](adr/0040-layout-request.md));
   - the `wasm32` start function, which mounts the islands.
3. `weave::app!()` includes that file at the crate root.

`weave build` runs the builds in this order:

1. `cargo build --lib --target wasm32-unknown-unknown --no-default-features --features hydrate`. Cargo writes `<lib>.wasm`, named after the library target: its `[lib] name`, or the package name with `_`. A library without a `cdylib` has no such file, and `weave build` stops before Cargo runs ([names of an app](operations/README.md#names-of-an-app)).
2. `wasm-bindgen` (as a library), which reads `<lib>.wasm` and writes `<app>.js` and `<app>_bg.wasm` (`<app>` is the package name with `_`) to a staging folder below the package folder `$CARGO_TARGET_DIR/weave/<app>/pkg/`. With `--release`, `wasm-opt` then makes the `.wasm` file smaller, and `weave build` writes `<file>.br` with Brotli level 11 beside each file that becomes smaller ([ADR 0039](adr/0039-brotli-files-at-build.md)). A release build of the first step also sets the size settings of the release profile that the app does not set, with `cargo rustc --crate-type cdylib` so that LTO runs ([ADR 0035](adr/0035-wasm-size-and-splitting.md#the-size-settings-of-weave-build---release-issue-224)).
3. `cargo build` for the server program
4. The staging folder is renamed to the hash of its content. Last, `weave-manifest.json` names that folder ([ADR 0017](adr/0017-hashed-browser-package.md)).

`weave dev` runs steps 1 to 3 and writes the plain files into the package folder, without a manifest.

## One request

1. axum matches the path and calls the page function with a `PageRequest`. The page functions of the request have one deadline (`App::timeout`). A function that is not done by then becomes an error.
2. The page returns a `PageResult`: a view, a redirect, "not found" or an error. A panic in the page function becomes an error. The result can carry response headers. The server sets them on the response for a view, a redirect and the 404 page. It can also carry `Metadata`.
   A redirect of the site takes only a path, and an external redirect only an `http` or `https` URL. Another target is an error.
3. The layouts wrap the view, from the folder of the page out to the root. Each layout that takes a second argument receives a reference to a copy of the request with the same values as the page; the server already made that copy before ADR 0040 ([ADR 0040](adr/0040-layout-request.md)).
   A panic in a layout or while rendering the page (for example, in an island outside `<Suspense>`) is caught around the whole layout and render step (`html()`). For a page, an action or a streamed page before the first byte, the server logs one line with the path and returns the error page with the status 500; it drops the headers and cookies that the page set, while keeping what an action already saved. When the 404 page or the error page panics in this step, the server returns the built-in 404 or 500 page directly without trying again. The message of the panic never goes to the browser. Late `<Suspense>` parts keep their own rule and show `error`.
4. After the page and after each layout, the server takes the `Head` nodes out of the tree. Their order is: the root layout, the inner layouts, the page. The elements of `Metadata` come before the ones of the page.
5. `weave_view::render_with_head` walks the tree and writes HTML. Text and attribute values are escaped. At the `<head>` element it adds the `Head` items. The last item of a kind replaces the earlier ones, so the page wins over the metadata and the layouts. The exceptions are `og:locale:alternate`, which is kept by its language, and `theme-color`: the renderer keeps the items of each `Head` apart, and the last source that has a `theme-color` gives all of them, one for each `media` ([ADR 0025](adr/0025-web-app-manifest.md)). A document without `<head>` cannot hold the metadata, and the server says so on the standard error stream.
6. At an island node the renderer opens a scope, runs the island function, writes
   `<weave-island data-name="…" data-props="…">` around its HTML, and disposes the scope. The wrapper has `style="display:contents"`, unless the policy has strict style attributes. Then it has no `style` attribute, and the server adds the rule `weave-island{display:contents}` in a `<style>` to a page that has an island or can get one from an enhanced form or from a link ([The frame of a page](#the-frame-of-a-page)).
7. If the page has an island, the server adds one `<script type="module">` before `</body>`. When `App::enhance_forms(true)` (the default) and the page contains a standard `<form method="post">` without `data-weave-reload`, the server adds a small inline form-enhancement script and hashes it in the CSP ([ADR 0011](adr/0011-server-functions-and-progressive-forms.md)). A page with no island, no enhanceable form and no `<main data-weave-shell>` has no script. `App::enhance_forms(false)` leaves out the form script. A page with `<main data-weave-shell>` has the script for links in its place, always, also without a form ([Links that swap the region](#links-that-swap-the-region)).
   The renderer also collects the component styles of the classes that it writes (`Rendered::sheets`). The server writes one `<style data-weave-css="<id>">` for each at the end of `<head>` ([ADR 0023](adr/0023-component-styles.md)).
8. With a content security policy, the server adds the header with the hash of each inline script and `<style>` of the document. `Rendered` gives the text of the ones that the view wrote.
9. When `App::base_path` or `App::base_path_nested` is set, the server prefixes emitted `/_weave/` asset URLs, dev event URLs, `PageResult::Redirect` targets, `Site` URLs, and injects `<meta name="weave-base-path">` so `#[server]` calls from islands target `{base_path}/_weave/fn/<name>` ([ADR 0010](adr/0010-base-path.md), [ADR 0011](adr/0011-server-functions-and-progressive-forms.md)). With `base_path_nested`, the server also nests the router under the prefix.

A view with `<Suspense>` goes another way after step 4 ([ADR 0018](adr/0018-streaming-suspense.md)):

1. The server polls the future of each boundary one time. A boundary that is ready gets its content in the tree.
2. When none waits, the page is one document, as above.
3. Otherwise the server renders the page with the fallbacks, builds the policy, and sends the document up to `</body>`. A HEAD request ends here.
4. A task of the answer runs the futures. For each one that finishes, it renders the content into a `<weave-part>` with its script and puts it into a queue. The body of the response sends the queue, then the `<noscript>` style and `</body></html>`. The task does not wait for the client. When the client goes away, the body is dropped, which stops the task and the futures.

`App::streaming(false)` waits for all futures before step 2.

A path without a page goes this way:

1. `/_weave/<file>` and `/_weave/<hash>/<file>` are files of the browser package: the plain names in `weave dev`, the hash folder after `weave build`.
2. For GET and HEAD, the server looks for the file in the `public` folder. It refuses `..`, a backslash and a name that starts with `.`.
3. If there is no file, the answer is the 404 page: `_404.rs` inside the root layout, or a built-in page.

`App::into_router` reads `weave-manifest.json` of the package folder one time. The files of the folder that it names also have `cache-control: public, max-age=31536000, immutable` ([ADR 0017](adr/0017-hashed-browser-package.md)).

A file of the browser package and a file of the `public` folder have a weak `etag` from the size and the modification time. When `if-none-match` of the request has the tag, the answer is 304 and the server does not read the content.

`asset` and `PageRequest::asset` name a file of `public/` with the hash of its content ([ADR 0022](adr/0022-hashed-static-files.md)). `asset` is an attribute value that the renderer asks for while it writes the HTML; the server gives it the URL through a context of that render (`crates/weave/src/asset_url.rs`). A request for a hashed name, when no file has exactly that name, reads and hashes the plain file: it has `immutable` only when the hash of those bytes is the one in the URL, else `no-cache`. Its `etag` comes from the content.

With `App::web_app`, the router also serves `/manifest.webmanifest`, unless `public/` has a file of that name. It reads the icon files once, when it is built (`crates/weave/src/web_app.rs`, `icon.rs`). Each page gets the elements of `<head>` as defaults of the renderer: each kind only when the document has no element of that kind ([ADR 0025](adr/0025-web-app-manifest.md)).

With `App::version`, the router also serves `/_weave/version.txt`, and each document with a `<head>` has `<meta name="weave-version">`. The program file is hashed one time, when the router is built (`crates/weave/src/version.rs`). In the browser, `new_version` asks that file and compares ([ADR 0026](adr/0026-new-version-signal.md)).

The routes of `App::api` are axum routes of the app below `/api/`, for a small backend ([ADR 0037](adr/0037-small-backend.md), [the guide](operations/small-backend.md)). `crates/weave/src/app/api.rs` puts one layer around each of them, inside `App::middleware`. A request goes this way:

1. For each method but GET, HEAD and OPTIONS, the server checks where it comes from, with the check of a form action (`Security::check_origin`). A refused request gets 403.
2. The request gets the values of `App::state` and the `Sessions` as extensions. A value of the same type that the request has already stays. Then it gets the limit of `App::body_limit`, which only a layer inside the router of `App::api` can change.
3. The handler runs with the deadline of `App::timeout`, and a panic is caught. Both give 500. The deadline ends with the answer, so it does not end an event stream.
4. The answer gets `cache-control: no-store`, unless it has its own. A 413 that is a plain text is written again as JSON. Before a 413 goes out, the rest of the body is read to a bound and thrown away, unless it is declared larger than the bound (`crates/weave/src/app/drain.rs`, [ADR 0038](adr/0038-refused-request-bodies.md)).

A wrong method on such a path gives 405. A path below `/api/` that nothing serves reaches the fallback of the app, after the files of `public/`, and gives 404. All errors that Weave makes here are JSON with the fields of `ServerFnError`. An app without `App::api` has none of this: such a path gives the 404 page.

The routes of `App::merge` are axum routes of the app too, without these rules. They are beside the pages. A route that returns `axum::response::sse::Sse` sends events to an island ([ADR 0019](adr/0019-server-sent-events.md)).

A page that has an `action` also answers POST. The generated `app()` calls `App::action` for each route file with `pub async fn action`, and `weave-build` finds it with `syn`. A POST goes this way:

1. The server checks where the post comes from (`Security::check_origin`). A refused post gets 403.
2. The `content-type` must be `application/x-www-form-urlencoded` or `multipart/form-data`, or the answer is 415.
3. The server reads the body with the limit of `App::body_limit` and the deadline of the request, and it parses the fields and the files. A body over the limit is read to a bound and thrown away before the 413, also for a server function; one that is declared larger than the bound is not read ([ADR 0038](adr/0038-refused-request-bodies.md)). A urlencoded body has at most 10,000 fields. `App::file_limit`, `App::part_limit` and a limit of 16 KiB for the header block of a part also apply to a multipart body. `PageRequest::form` reads a field, `PageRequest::file` a file ([ADR 0016](adr/0016-file-uploads.md)).
4. The action runs like a page function and has the same layouts. A redirect is 303. A view has `cache-control: no-store` and may have a status from `PageResult::status`. "Not found" gives the 404 page and never a static file.

With `App::sessions`, a `PageRequest` can read a signed session from its cookie and make the cookie that starts or ends one. When the request carries the session cookie or a signed cookie (a value `v1.<digits>.…`), or the response sets one, the response of a page (also a redirect, the 404 page, the error page and a streamed page) has `cache-control: no-store`, unless a page function set `cache-control` ([ADR 0020](adr/0020-sessions-and-signed-cookies.md)). Static files and the browser package do not change.

State, request extensions, form fields and uploaded files are in an `Arc`, so a copy of a `PageRequest` does not copy them. `App::middleware` wraps the router after the fallback and before the layers below.

`App::site` can add two more routes. `/sitemap.xml` collects its URLs for each request: the pages without a parameter, then the entries of the app. `/robots.txt` is a text that the server makes one time. Weave takes the public URL of the site only from `Site`, never from the request.

For a site that is not indexable, a layer sets `x-robots-tag: noindex, nofollow` on every response.

Another layer adds the security headers that a response does not have. It covers pages, files, the routes of `App::api` and `App::merge` and the 404 page.

Another layer wraps the whole router: `tower_http::compression::CompressionLayer`. It compresses a response with Brotli or gzip when the request accepts it, and it sends `vary: accept-encoding`. It leaves images (not SVG), event streams and small responses as they are, so the event stream of the development mode is not compressed. `App::compression(false)` leaves the layer out.

A static file is compressed one time ([ADR 0036](adr/0036-compress-static-files-once.md)). Inside that layer, a second one (`crates/weave/src/compressed.rs`) takes a `GET` answer that is a file of the browser package, a file of `public/` or a file of Surface below `/_surface/`. On a miss for Brotli of a file of `/_weave/`, it reads and verifies `<file>.br` beside the file on a blocking thread instead of compressing ([ADR 0039](adr/0039-brotli-files-at-build.md)). When the `.br` file is missing or fails the check, or for any other file, it compresses the bytes with level 6 at the first request and keeps them, by the SHA-256 of the plain bytes, the encoding, and the path of the possible `.br` file (`None` for `public/` and Surface): at most 32 MiB and 1024 entries, and no file over 8 MiB. Two files are compressed at the same time, and the tasks of the files in work or in line hold at most 32 MiB of plain bytes. The layer around it sees `content-encoding` and leaves the answer as it is. Pages, streams and an answer with a cookie, `private` or `no-store` pass through. The development mode has no cache.

For "not found" from a page the server also looks for the file in the `public` folder, then the answer is the same 404 page. So `/style.css` reaches the file when a route such as `/{city}` matches it first.
For an error the server writes the message to the standard error stream. The answer is `_error.rs` inside the root layout, or a built-in page, with the status 500. The message does not go to the browser.

## Development mode

`weave dev` watches `src/`, `public/`, `Cargo.toml` and `build.rs` of the app, and the paths of `--watch`.

1. Changes that are less than 200 ms apart are one change.
2. If all changed files are below `public/`, the CLI only starts the server again. If not, it builds first, with the plain names and without `wasm-opt`.
3. If a build fails, the CLI prints the error, and the server that runs stays.
4. Each start of the server gets a new value of `WEAVE_DEV_BUILD`.
5. `weave::serve` reads the variable and calls `App::dev`. Then every page gets one more script before `</body>`, and the router gets `/_weave/dev/events`.
6. The script opens the event stream. The stream sends the build one time, then stays open. When the browser keeps the page (the back/forward cache), the script closes the stream, and opens it again when the page shows again ([ADR 0002](adr/0002-dev-reload.md), decision 9).
7. When the server stops, the script connects again. When the build of the new server is not the build of the page, the script loads the page again.

Without `WEAVE_DEV_BUILD`, Weave omits the reload script and the event stream. The island loader and the form script follow the rules in step 7 of the page request flow.

## In the browser

1. The script loads `{base_path}/_weave/<hash>/<app>.js`, which loads the `.wasm` file. Without a manifest there is no `<hash>/`.
2. The start function finds each `weave-island` element.
3. It reads the name and the props, finds the island in `ISLANDS`, and runs the island function.
4. It hydrates the server-rendered DOM nodes in place using comment anchors (`<!--weave:s-->` for `Show`, `<!--weave:f-->` / `<!--weave:k:...-->` for `For`, and `<!--weave:t-->` between adjacent text nodes), attaching event listeners and falling back to fresh DOM creation only on mismatch ([ADR 0012](adr/0012-true-hydration-and-v04-reactivity.md)). An item of `<For>` shows new content through its signal and keeps its focus ([ADR 0024](adr/0024-keyed-list-items.md)).
5. For each reactive text or attribute it creates an effect. A reactive boolean attribute adds or removes the bare attribute. A signal write updates only that node. Signals created with `shared_signal` persist across islands on the same page ([ADR 0012](adr/0012-true-hydration-and-v04-reactivity.md)).
6. After the island is in the document, it runs the `on:mount` hooks (`Element::on_mount`) in the scope of the island. A hook gets the DOM node and can register `on_cleanup`. See [ADR 0007](adr/0007-island-mount-hook.md). Until step 4 is done, the island has no listeners: no handler runs for an early click, and the click is not replayed. Links and forms work without the island. The [README](../README.md#before-an-island-is-ready) says what an app can do.
7. An island that calls `event_source` opens its connection when its function runs. `on_cleanup` closes it when the scope of the island goes away ([ADR 0019](adr/0019-server-sent-events.md)).
8. An island that calls `new_version` joins the one watcher of the page. The watcher asks only while the page is visible, and ends when the last of these islands goes away ([ADR 0026](adr/0026-new-version-signal.md)).

## Surface components that follow a signal

`live(source)` of `weave-surface` makes a Surface `Live<T>` from a signal or a closure, for the `live_…` setters of the component options ([ADR 0032](adr/0032-signals-in-surface-components.md)).

- **On the server** it reads the source once. Surface writes the first values into its tree, and `to_view` converts that tree as any other. So the view is `Send`, and the text is escaped once.
- **In the browser** Surface hands each element with a live part to `WeaveHost::bind_element`, and each live text to `bind_text`. `crates/weave-surface/src/bind.rs` turns a flag into a `DynamicFlag` and a text into a `Dynamic`. An optional attribute, one class, and the properties `value` and `checked` get an effect from an `on:mount` hook. The element stays, with its focus.
- **Before the island starts** the user can already type. Weave keeps that value and sends the missed `input` and `change`, so the signal gets it.
- The script `surface-elements.js` sees the change of the DOM and does the rest: the modal layer, the counter, the panel of a tab.

The value of a password field is only a property, never HTML.

## Scope slots

`scope_slot` in `weave-reactive`, which `weave` re-exports, makes a scope that is smaller than an island, for a dialog or a screen ([ADR 0028](adr/0028-loading-and-timers.md), decisions 5 to 7). The running scope or effect owns the slot. An event handler calls `enter`, which ends the scope in the slot and runs a function in a new one, or `clear`. The end of the owner, for example the unmount of the island, ends the scope in the slot.

## Timers

`weave-async` holds one `Driver` for all platforms. It keeps the timers, sorted by due time and then by age, and the futures, which it polls itself. A `Host` gives it three things: the time, a call at a time and a call soon from any thread. One run polls the futures that are ready, runs one timer that is due, and starts again. It stops after 1,000 steps and asks the host for another run.

A timer belongs to the scope that made it, and keeps the driver that was set for the thread then. Without a driver, as on a server, nothing runs and nothing is kept. A callback runs in a `batch`, outside any scope. `weave_async::testing::TestClock` is the host of a native test: time moves only when the test says so. `weave` re-exports these names, and the module as `weave::testing`.

In the browser the host of the page is there from the start: an island only calls `timeout`. It reads `performance.now`, keeps one `setTimeout` for the next due time and none when no timer is left, and polls a future that is new or woken in a microtask. A time of more than about 24 days, which `setTimeout` cannot take, is split. The driver of the page is made at its first use and never released: the end of a scope removes its timers. An app that uses none of this has none of it in its `.wasm` file.

## Loads

`load(key, fetch)` in `weave-async`, which `weave` re-exports, keeps the value of a key from an async function of the app ([ADR 0028](adr/0028-loading-and-timers.md), decisions 8 to 20 and 27 to 33). Its state is three signals: `value`, `error` and `running`, which one batch writes. The running scope owns the load.

An effect reads `key`. A new key cancels the request of the old one and forgets its value and error. A load has at most one request at a time: triggers during it give one more after it. A request starts in a later step of the driver, so an island hydrates with the state that the server wrote. `gather`, `edit`, `retry` and `time_limit`, 30 seconds by default, are settings and calls of the handle.

The function gets a `Cancel`, and the driver drops its future. In the browser, `Cancel::abort_signal` gives the signal for a `fetch`, and `Cancel::flag` gives a flag for another thread. Without a driver, as in a server render, `key` runs one time, `fetch` is never called, and the HTML is the loading state. In a native test, `weave_async::testing::Calls` holds each call until the test answers it.

## Writes

`write(send)` in `weave-async`, which `weave` re-exports, sends a change with an async function of the app ([ADR 0028](adr/0028-loading-and-timers.md), decisions 21 to 26). `run(input)` calls `send` at once, one time, and gives `false` while the last one runs. Weave never sends a write again: there is no `retry`. The state has the three signals of a load and `progress`, and `on_done` gets the input and each result. The time limit is 60 seconds by default.

`write_each(key, send)` is one write for many things. One key runs once at a time, and different keys run together. `running(&key)` gives the input that is on its way. It has no `value` and no `error`: `on_done` gets each result. Make it in the island, not in an item of a list, so that a failure still tells somebody after the item is gone.

The end of the scope ends a load but not a write. The call goes on to its answer or its time limit, and nobody is told. `cancel` stops it. Both kinds share one core, which keeps the calls by their key: a `write` has one key. Without a driver, as in a server render, `run` gives `false`.

`progress()` of a `write`, and `progress(&key)` of a `write_each`, give the bytes that were sent and the total of the run that is on its way ([ADR 0030](adr/0030-files-over-http.md), decisions 11 to 17). The function of the app reports them with `Cancel::report_progress`, and `http::Request::send_with_progress` does that for an upload. The `Cancel` knows the run only by its number and holds no strong reference to the write. A report after the end of the run or of the scope finds nothing and does nothing.

## Requests over HTTP

`weave::http::Request` is a small helper for the async function of a `load` or a `write` ([ADR 0028](adr/0028-loading-and-timers.md), decisions 53 and 54). It sends GET, POST, PUT, PATCH or DELETE with a JSON body or as `multipart/form-data`, and puts the base path before a path of the app. The `Response` keeps the bytes and the headers of the answer: `bytes`, `into_bytes`, `text`, `json` and `header` read them. `HttpError` keeps the status, the body and `Retry-After`. It takes the `Cancel` of the function, so a cancel aborts the request. It does no authentication and never sends twice.

`Multipart` is a list of parts, `text` or `file` ([ADR 0030](adr/0030-files-over-http.md)). In the browser, `Request::multipart` makes a `FormData` of it, so an app without a form has none of that code. The browser writes the body and the `content-type` with its boundary. `http::File` is a file from bytes, or in the browser one that the user chose. The bytes of the second kind stay outside of the memory of the island. On the server and in a native test the parts can be made too, but not sent. The cancel covers the whole request: the upload, the wait and the body of the answer.

`send_with_progress` is `send` with `XMLHttpRequest` in place of `fetch`, which says nothing about the bytes that were sent. Both ways share the code for the headers of the request and for the answer, and have the same rules. The function reports to the `Cancel`, and the `write` shows it: see [Writes](#writes). The code for `XMLHttpRequest` is only in the `.wasm` file of an app that calls `send_with_progress`. The listener for the progress makes the browser send a CORS preflight for each such request to another origin.

A call of a `#[server]` function uses the same `fetch`, with an `AbortController` of its own: when its future is dropped, the browser stops the request. On the server, the function itself runs. `Request` gives an error outside the browser, and so does the call of a server function in a native build without `ssr`. A native test uses `testing::Calls`.

## The driver on the desktop

`timeout`, `interval`, `debounce`, `load`, `write` and `write_each` run in a desktop app with the driver of the browser and another host ([ADR 0028](adr/0028-loading-and-timers.md), decisions 42 to 46).

- Each `WeaveApp` has its own driver. It is the driver of the thread while code of the app runs: `setup`, an action, a hook, a receiver, the view function and a cleanup.
- The host reads `Instant`. One thread, which starts with the first timer, sleeps until the next due time and then calls the wake function of the app. A future calls the same function when it is ready.
- `WeaveApp::wake` runs the receivers in one batch and then the driver, where each callback has its own batch. `after_change` and the title follow. So a timer or an answer builds the view as a message of a thread does.
- The end of the app drops the timers, the loads and the running writes, and ends the thread.
- In a test, an app that is made under a `TestClock` uses it in place of its own host. `Harness::advance` moves that clock, and wakes and draws the app at each due time.

## The states of an enhanced form

The form script marks the form, and the app styles the marks:

- While a post is on its way: `aria-busy="true"` on the form, `aria-disabled="true"` on the pressed button.
- When the server cannot be reached, gives no answer within 60 seconds, or answers with another status than 2xx or 422: `data-weave-error` on the form (`network` or the status), and a `weave:error` event. Nothing is swapped.

A form that goes to another Weave app on the same origin loads that app as a whole page. An address outside of the base path is left to the browser. Inside of it, the other app refuses the post before its middleware and its action (`crates/weave/src/app/foreign.rs`), and the script sends the form through the browser.

After a swap the script moves the focus. [ADR 0011](adr/0011-server-functions-and-progressive-forms.md) gives the rules.

## Islands after a form swap

The form script replaces `<main>` (or the children of `<body>`) with the one of the answer. It fires `weave:before-swap` on the old region and `weave:after-swap` on the new one. Both events bubble.

1. The islands that the app started (`mount_islands`) listen on the document.
2. Before the swap they unmount each island inside the old region: the effects stop, the `on_cleanup` functions run and the listeners are released.
3. After the swap they hydrate each `weave-island` of the new region one time. An island outside the region stays as it is.

The state of a replaced island starts again from the props of the answer. A `shared_signal` keeps its value.

A page without an island did not load the browser package. When the answer has an island, the form script adds the loader script of the answer. So a page with an enhanced form, in an app that has islands, allows that script and `'wasm-unsafe-eval'` in its policy. It loads nothing before the swap. [ADR 0011](adr/0011-server-functions-and-progressive-forms.md) gives the reasons.

Islands that an app mounts with `mount_islands_with_handles` belong to the app. A swap does not unmount or mount them.

Back and Forward to another path or query load a whole page. A click on a link inside the page, and Back from it, load nothing ([ADR 0011](adr/0011-server-functions-and-progressive-forms.md), decision 16). A page with `<main data-weave-shell>` has other rules: see the next part.

## Links that swap the region

On a page with `<main data-weave-shell="name">`, a click on a link replaces only `<main>`, and Back and Forward do the same. [ADR 0031](adr/0031-soft-navigation.md) gives the rules.

1. `crates/weave/src/links.rs` holds the script. Its text is the same on each marked page. It has the code for links, and with `App::enhance_forms` the code for forms in the place of the form script. An attribute of the `<script>` element carries the loader of the browser package, so the policy of such a page in an app with islands has the hash of the loader and `'wasm-unsafe-eval'`.
2. The script reads the frame and the shell key of the page when it starts. It asks for the page of the link with `fetch`, and swaps only an answer of the same origin whose `<main>` has the same frame. All else loads as a whole page.
3. Before the region goes into the page, the script takes out each script that runs, and it reads each `<noscript>` as an inert `<template>`.
4. The two swap events fire as for a form, so the islands follow in the same way.
5. Each history entry has a mark in `history.state.weave`: an ID for its scroll position and the ID of its region. The positions are in `sessionStorage`.
6. A page that streams is swapped as soon as its `<main>` is complete, with the fallbacks. The script reads the body piece by piece, and moves each part that is complete into its boundary, with the two swap events. A click or Back to another region aborts the request, so the server drops the futures.

## The frame of a page

`<main data-weave-shell="name">` in a layout names the shell, which is all around `<main>` ([ADR 0031](adr/0031-soft-navigation.md), decisions 5 and 6). The frame is a hash of what must be the same in two pages before `<main>` of one can go into the other: the list is below. The rest of the shell, for example the text of the menu, can differ, and a swap leaves it as it is. The script for links reads it.

1. While `weave-view` writes the HTML, it also notes what belongs to the shell (`crates/weave-view/src/shell.rs`): the attributes of `<html>` and `<body>`, each `<base>` and `<meta http-equiv>`, and the stylesheets, styles and scripts outside of `<main>`. It notes a `<style>` or a script inside of `<main>` too.
2. `crates/weave/src/frame.rs` adds the base path, the HMAC of the session, the text of the script for links, the address of the browser package and the version, and hashes all of it. It writes `data-weave-shell-key` and `data-weave-frame` on `<main>`.
3. A page gets no frame when its `<main>` has a `<style>` or a script that runs, when the page sets its own policy, or when its response changes the session. The server says so one time for each route and reason. The key is still there. For a changed session it also has the new value, so no other page has it.
4. Under strict style attributes, a marked page of an app with islands has the rule `weave-island{display:contents}`, also without an island.

The attribute counts on the first `<main>` outside of an island and of a `<Suspense>`. Elsewhere it does nothing, and the server reports it. A page without the attribute has the bytes that it had before.

## Parts of a streamed page

The script of a part moves the nodes of `<weave-part>` into the `<weave-suspense>` with the same ID and fires the two swap events, so the islands follow as after a form swap. `mount_islands` does not mount an island inside a `<weave-part>`. The form script does the same move in the parsed answer before the swap. A part carries the component styles that the answer does not have yet in `data-weave-css`; both scripts add them to `document.adoptedStyleSheets` before they move the nodes, and `window.__weaveCss` holds their ids ([ADR 0023](adr/0023-component-styles.md)).

## Static export

[ADR 0021](adr/0021-static-site-generation.md) gives the design. `App::export` (`crates/weave/src/app/export.rs`) builds the router of the app without streaming, compression and the development mode, and calls it once for each page, without a socket. It collects all problems first and writes the files only when there is none. `headers.rs` in the folder `export` puts the policy and `noindex` into the document, `path.rs` makes a file name from a URL path, `files.rs` finds two sources for one file, and the export copies each file that a page named with `asset` under its hashed name.

`weave build --static` (`crates/weave-cli/src/static_site.rs`) builds as usual, runs the server binary with `WEAVE_STATIC_DIR` set to a staging folder beside the output, and replaces the output with a rename.

## Browser tests

[ADR 0009](adr/0009-browser-tests.md) gives the design. `weave_browser_test::TestServer` serves the router of an app on a free port. `weave_browser_test::Page` is one tab of its own headless Chromium with a new profile. A test types and clicks as a user does, waits for a condition in the page, and can:

- set the viewport in CSS pixels before loading a page or during interaction (`Page::set_viewport`)
- turn off the scripts of the page
- read requests, console output and violations of the content security policy
- hold, fail or answer POST requests, or the requests of each method to one path (`PostRule`), and see which requests the page cancelled
- check that there was no full page load (`mark_window`, `window_is_marked`)
- move the time of the page: with the script `weave_browser_test::CLOCK` (`Page::run_before_load`), `performance.now`, `Date.now` and each `setTimeout` with a delay wait for the test

For what no driver of Safari can see, the server helps. A server of `TestServer::watch` records the requests with their headers, holds, refuses or cuts them, gives a `localhost` URL beside the one of `127.0.0.1`, and collects the reports of the content security policy. It closes each connection after one answer, and it removes `report-to` from the policy. `Page::open_basic` gives a page with only the functions that the driver of Safari has, for the tests with `needs any browser` ([ADR 0029](adr/0029-browser-qualification.md), decisions 12 and 13).

`Page` holds the waits, the click rules and the failure texts. A driver below it speaks the protocol of one browser. There are three. The module `cdp` has the commands of the DevTools protocol, for Chromium. The module `bidi` has those of WebDriver BiDi, for Firefox. These two do the same, except for the manifest as the browser read it and the reasons against an installation: Firefox has no command for them. The levels of the console, the line for a load that failed, and the form of a violation are the same in both. The texts of an exception and of an error of the browser are those of the browser, so they differ. ADR 0029 lists the other differences that are known. The module `classic` has the commands of classic WebDriver, for Safari. It does much less: only the pages of `Page::open_basic`, and it sees no console, violations or requests. It starts only when `CI` is set. One safaridriver serves a whole test program, with one session at a time. The variable `WEAVE_BROWSER` chooses the browser. A method that a driver does not have panics with the name of the browser and the method, and never gives an empty answer ([ADR 0029](adr/0029-browser-qualification.md)). Each browser has a guard process that stops it when the test program ends, and only a few tests on a computer have a browser at the same time ([ADR 0034](adr/0034-browser-limit-and-cleanup.md)).

A failed check shows the address and the HTML of the page, the fields, the requests, the console and the violations. A marker says which browsers a test needs: `#[ignore = "needs Chromium"]`, `#[ignore = "needs Chromium or Firefox"]` or `#[ignore = "needs any browser"]`, which is for Safari too. The default is the second one: a test has `needs Chromium` only for a function that only Chromium has, or for a large defect with its own issue. The browser job discovers every package with a marked test. It checks the test driver, the suite of `examples/qualify`, the todos form,
the hello hydration and keyed updates, the static export of the guide from a plain file server, and the Surface showcase under a base path. [Operations](operations/README.md#browser-tests) says how to run them.

## Thread model

- A page function is `async`, and its view is `Send`. It must not hold a signal.
- The signal runtime is thread-local, and `ReadSignal`/`WriteSignal` are `!Send + !Sync` (enforced via `compile_fail` doctests). On the server it is used only inside `render`, which is synchronous.
- While a `ReadSignal::with` or an `update` runs, its value is borrowed: effects wait until it ends ([ADR 0024](adr/0024-keyed-list-items.md)).
- `weave_reactive::batch` defers and deduplicates subscriber effects and `memo` recomputations across nested calls and cleans up pending state on panic unwind. `weave_reactive::memo` creates a prioritized derived `ReadSignal` that notifies downstream readers only when `*current != next`.
- In the browser there is one thread. The generated start function releases island scopes when a form swap replaces their region. An app using `mount_islands_with_handles` owns the handles and calls `unmount` itself.

## Desktop apps

A desktop app does not render HTML. It keeps its state in Weave signals and draws with Surface. [ADR 0008](adr/0008-desktop-bridge.md) gives the design.

1. `weave_desktop::WeaveApp` implements `surface_app::Application`. A `setup` function makes the signals in a root scope and returns the view function.
2. A native host, for example `surface-platform`, runs the app in a `surface_app::Runtime`. The app chooses the host. The bridge does not depend on one.
3. A component carries an `Action`, a closure. `surface-app` runs the queued closures, then asks for one new view, however many signals they wrote. `WeaveApp` wraps `update`, `wake`, `attach_queue`, and mutating hooks in `weave_reactive::batch` so effects and memos run once per action, and once for all receivers of a wake. One event can cause more than one such flush, and a view can also be built without an action. So the view function has no side effects.
4. The view function builds the whole view each time, in a new scope tracked by `View::lifetime()`. The binding owns the marker independently of any modal transform. Dead scopes (refused candidate views or previously replaced views) are disposed on the next build, keeping the active installed view's scope alive across any number of consecutive refused views.
5. Background work sends queued values through a `Sender` (`Setup::sender`), keeps only the newest unread value through a single-slot coalescing `LatestSender` (`Setup::latest`), or says "something changed" through a `Notifier` (`Setup::notifier`). All three wake the host, and the UI thread drains them inside one `batch` on `wake`.
6. `setup` can also register hooks: the message queue, code that runs after each change, a title that follows the state, the viewport, the columns and rows that fit a character grid, watched post-layout node geometry (`node_geometry_changed`), each animation frame (`animation_frame`), the close request, appearance and display contrast changes, text scale, transient cancel (`Escape`), the keyboard shortcuts, and `wake_on_redraw`, which holds frequent wakes until the next frame (while the window cannot draw, the host runs them at most about 60 times a second).
7. A test has no host. `weave_desktop::testing::Harness` runs the app in a `surface_app::Runtime` with no window: it gives the app a wake handle, takes the wakes of the background threads, routes keys in host order via `Harness::key_stroke`, and draws with a fixed text cell. It does not hold a wake for a frame.

`examples/desktop` is one window with these parts. It is a member of the root workspace and uses the root `Cargo.lock`. Its Surface crates come from `[workspace.dependencies]`, so the Surface revision is set in one place.

Desktop apps that build their UI with Material Design 3 opt into `weave-surface` with `default-features = false, features = ["desktop"]` ([ADR 0014](adr/0014-weave-surface-dual-track-md3.md)). `weave_surface::desktop` sits above `weave-desktop` without adding Material dependencies to `weave-desktop` itself, providing `DesktopTheme` (reactive `Density`, `TargetMode::Auto`, `MotionScheme::Expressive`) and stateful reactive UX controllers (`MenuState` / `ContextMenuState` with viewport edge flip, 500ms typeahead, and focus restoration; `SegmentedControl`; `BannerView`; `TooltipState`; `SnackbarQueue`; and `SearchState`). `examples/desktop` exercises these controllers with Compact density.

The trigger controller passes the original rectangle and viewport to Surface.
Surface places the menu after layout, with its real height, so a tall menu
can scroll below its trigger. `resolve_layout` (`Theme::command_menu_layout`)
is only an estimate from the item heights. A context menu uses the pointer position.
