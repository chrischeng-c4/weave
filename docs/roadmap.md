# Roadmap

This document gives the order and the scope of the versions from the MVP to 1.0.
It does not give the design of a feature. Each version gets its own plan before the work starts.

The versions have no dates. A version is done when its "Done when" list is true.

## The order

Four rules set the order:

1. Do first what makes the later work faster. File watch is first, because every later version uses it.
2. Do first what has low risk. Routing and layouts change only the code that `weave-build` generates. They do not change the renderer.
3. Follow the dependencies. Form actions need server functions. Streaming SSR needs true hydration, because a late part of the page must attach to nodes that exist. SSG needs head management and static files.
4. Put the breaking changes early. A 0.x version can change the API. The API changes less as 1.0 comes closer.

## v0.1: MVP

Status: done.

- The server renders every page. Only islands run in the browser.
- `view!`, `#[component]` and `#[island]`.
- File routing with one root layout.
- `weave build` and `weave dev`.

## v0.2: developer experience, routing and layouts

Status: done.

Scope:

- `weave dev` has file watch. It builds again after a change, and the browser reloads the page.
- An error in `view!` points to the correct place in the source.
- Nested layouts: a `_layout.rs` in any folder of `src/routes`.
- Catch-all routes.
- Static files of the app, from a `public/` folder.
- A custom 404 page and a custom error page.
- A second example. It shows `#[component]`, a redirect and query parameters.

Done when:

- You change a route file, and the browser shows the new content without a manual step.
- Integration tests cover nested layouts and catch-all routes.

Notes:

- The file watch has unit tests for its decisions. The path from a file change to the reload in the browser was checked by hand, in Chromium only.
- [ADR 0002](adr/0002-dev-reload.md) gives the design of the reload.

## v0.3: data and forms

Status: done (`App::state`, `App::middleware`, `Cookie`, form actions, origin checks, `#[server]` functions, progressive form enhancement, and `App::base_path` / `App::base_path_nested`).

Scope:

- App state that every page function can read, for example a database pool. Done.
- Server functions: `#[server]` lets an island call a Rust function on the server over `POST {base_path}/_weave/fn/<name>` with JSON and origin checks. Done.
- A form posts to a Rust function and works without JavaScript. `App::enhance_forms` can update eligible forms in place. A swap replaces islands inside the affected region and preserves those outside it. See [ADR 0006](adr/0006-forms-and-origin-check.md) and [ADR 0011](adr/0011-server-functions-and-progressive-forms.md).
- Cookies and response headers from a page. Done.
- Signed cookies and sessions. Done in v0.11.0: see [ADR 0020](adr/0020-sessions-and-signed-cookies.md). Not done: a store on the server, encryption and sliding expiry.
- Middleware: `App::middleware`. Done.
- File uploads: `multipart/form-data` in form actions, held in memory, with limits. Done after v0.6.0: see [ADR 0016](adr/0016-file-uploads.md). Not done: streaming to the disk or to a store, and a progress bar of a form.
- Subpath deployment: `App::base_path` and `App::base_path_nested` with `PageRequest::base_path` and `PageRequest::href`. Done.

Done when:

- A todo example adds an item with JavaScript off. Done: `examples/todos`.
- The same example adds an item without a full page load when JavaScript is on. Done: verified in headless Chromium in `examples/todos/tests/`, with the states for sending, errors and focus.

## v0.4: rendering, part one

Status: done (`weave-reactive` `shared_signal`, `weave-view` `<Show>`, `<For>`, and cursor-based true hydration in `dom.rs`).

Scope:

- True hydration: an island keeps the DOM nodes that the server sent and attaches listeners and reactive anchors in place. Done.
- Reactive conditions (`<Show>`, `show`) and keyed lists (`<For>`). Done.
- An item of `<For>` shows its new value and keeps its focus, through its signal. Done in v0.14.0: see [ADR 0024](adr/0024-keyed-list-items.md). Before, a new value under the same key was dropped.
- State that islands share (`shared_signal`). Done.
- Head management: a page sets its own `<title>` and `<meta>`. Done ahead of the version, with the component `Head`.
- A DOM node hook (`on:mount`), `on_cleanup` and `Mounted::unmount` for islands. Done ahead of the version: see [ADR 0007](adr/0007-island-mount-hook.md).

Done when:

- After hydration, the DOM nodes of an island are the same nodes that the server sent. A test proves it. Done.
- An input keeps its focus and its text through hydration. Done.

## v0.5: rendering, part two

Scope:

- Streaming SSR with suspense: slow data does not block the rest of the page. Done in v0.9.0, not in v0.5: see [ADR 0018](adr/0018-streaming-suspense.md).
- A CSS pipeline: styles per component, and a page sends only the styles it uses. Done in v0.13.0: see [ADR 0023](adr/0023-component-styles.md). Not done: a preprocessor, Tailwind and minifying.

Done when:

- On a page with slow data, the frame arrives first and the content arrives later. A test proves that the response has more than one part. Done.

## v0.6: ready for production

Scope:

- Static generation (SSG): the build writes the pages as files. Done in v0.12.0: see [ADR 0021](adr/0021-static-site-generation.md).
- Asset names with a content hash, and cache headers. Done ahead of the version for the browser package ([ADR 0017](adr/0017-hashed-browser-package.md)), with the compression of responses and an `etag` with the status 304 for static files. Done in v0.13.0 for the files of `public/`: see [ADR 0022](adr/0022-hashed-static-files.md).
- Response compression.
- `wasm-opt` to make the WebAssembly file smaller. Done ahead of the version: see [ADR 0017](adr/0017-hashed-browser-package.md).
- `weave new` to create an app.
- An app on the home screen: web manifest, icons and head elements. Done in v0.15.0: see [ADR 0025](adr/0025-web-app-manifest.md). A signal for a new version of the app is done in v0.15.0 too: see [ADR 0026](adr/0026-new-version-signal.md). A service worker is separate work.

Done when:

- The example app builds to static files, and any static file server can serve them. Done: `examples/guide` with `weave build --static`.
- The size of the WebAssembly file has a baseline number in the documents. Done: see [the sizes](operations/README.md#sizes-of-the-webassembly-files).

## v1.0: stable

Scope:

- The public API is frozen. A semver policy is written.
- The crates are on crates.io.
- Complete user documentation.
- Checked in Chromium, Firefox and Safari.
- A security check of escaping, file paths and the deserialization of island props.
- `weave upgrade` and `weave issue`.

Done when:

- Every public item has documentation.
- The records of the three browser checks are in the repo.
- `cargo publish --dry-run` passes for every crate.

## After 1.0

These items are not in this roadmap:

- ISR: the server makes a static page again after a set time.
- Hot module replacement that keeps the state. v0.2 does a full page reload.
- One WebAssembly file for each island.
- Routes for more than one language.
- Image optimization.
- An edge runtime (WASI).

## Live updates

Done ahead of the versions: `event_source` for server-sent events in islands ([ADR 0019](adr/0019-server-sent-events.md)).

Not done: WebSocket, sending data to the server over the connection, a broadcast helper on the server, and one shared connection for all tabs.

## Data loading and timers in islands

Built: timers, a test clock, `load`, `write` and `write_each`, with a host for the browser and one for the desktop, and `http::Request` for the browser, with `multipart/form-data`, binary answers and the progress of an upload ([ADR 0030](adr/0030-files-over-http.md)). The example is `examples/approvals`, and the guide is in the README. [ADR 0028](adr/0028-loading-and-timers.md) gives the design, which the maintainer accepted, and the issues in their order.

Not planned with it: a store or a cache for the page, a reload on focus or on reconnect, a retry by default, a retry of a write, and a load during server rendering.

## A small backend

Built: `App::api`, the routes of a small backend below `/api/*` for the web, with [a guide](operations/small-backend.md) that says when an app needs a backend of its own. The example is `examples/approvals`.

Accepted, and not built: the same routes in a desktop app, in a process beside it, or behind a remote API. Each part waits until an app needs it. [ADR 0037](adr/0037-small-backend.md) gives the design and the parts.

## Soft navigation

A click on a link that replaces only `<main>`, so the shell of a console with its event stream and its islands goes on. [ADR 0031](adr/0031-soft-navigation.md) gives the design and the steps. Built: step 1, a link inside the page, step 2, the frame that the server writes, step 3, the links, step 4, late parts, and step 5, the example `examples/console` with its guide in the README. Open: the [manual checks](operations/soft-navigation-checks.md) in Safari and with a screen reader.

## Locales

Accepted, and not built: Weave chooses one locale for each request and gives it, with the catalog of the app, to the server and the islands. The app formats its texts. The work waits until an app needs a translation. [ADR 0033](adr/0033-locales.md) gives the design and the parts.

## SEO

SEO support is in the crate `weave`. It was done ahead of the versions above.

Done: `Site`, the metadata of a page, `/sitemap.xml`, `/robots.txt`, a switch that stops the listing of a whole site, permanent redirects, and redirects that stay on the site.
Also done: the Open Graph locale and image details, the `SitemapIndex` builder, `robots.txt` groups for more than one user agent, and a redirect with `no-store` and `noindex` (`PageResult::tracking_redirect`).
[ADR 0004](adr/0004-seo.md) gives the design.

Not done:

- Routes for more than one language. See "After 1.0". A page can already name its language versions.
- A component for JSON-LD. A page can write the script in `Head`.
- Share images that weave makes.
- One form of a URL: the `/` at the end and upper case. A page can send a permanent redirect itself.
- A command that checks the pages of an app.

The tests check the text of the responses. How a search engine or a social network reads it was not checked: that needs a public site.

## Security

This was done ahead of the versions above.

Done: security headers on every response, HSTS and a content security policy that the app turns on, a time limit for page functions, and protection against cross-site requests: the origin check of form actions, `#[server]` functions and the routes of `App::api`. [ADR 0005](adr/0005-security-headers.md) gives the design of the headers, and [ADR 0006](adr/0006-forms-and-origin-check.md) the design of the origin check.

Not done:

- A nonce, and a `Csp` value for one page.
- A time limit for reading a request in `weave::serve`, and rate limits. A proxy in front of the server gives both.

The security check of v1.0 is a separate item.

## Integrations

An integration is a crate of its own. The crate `weave` does not depend on it, and it is not part of a version above.

| Crate | State |
|---|---|
| `weave-firebase` | Done: the script for Google Analytics and App Check, the check of App Check tokens on axum routes, the token for islands, and the check of Firebase Auth ID tokens ([ADR 0015](adr/0015-firebase-auth.md)). Not done: replay protection, App Check for pages, sign-in, session cookies, revoked tokens, Firestore and Firebase Hosting. The path with a real Firebase project has no automatic test. |
| `weave-surface` | Dual-track Material Design 3 (M3 Expressive) bridge ([ADR 0013](adr/0013-weave-surface-bridge.md), [ADR 0014](adr/0014-weave-surface-dual-track-md3.md)). **HTML track (`default = ["html"]`, optional `ssr`):** `WeaveHost`, `to_view`, ergonomic builders for all 40 MD3 HTML & Light-DOM component families, Density (`0..-3`) and Motion (`Expressive`/`Standard`) attributes, `base_path`-aware `<SurfaceStyles>`/`<SurfaceScripts>`/`theme_style`, and `ssr` `assets_router()` under `/_surface/` with zero Canvas/Taffy/wgpu dependencies. **Desktop track (`desktop` feature, `weave_surface::desktop`):** reactive `DesktopTheme` (`Density`, `TargetMode::Auto`, `MotionScheme::Expressive`) and stateful MD3 UX controllers (`MenuState`/`ContextMenuState` with viewport flip + 500ms typeahead + focus restoration, `SegmentedControl`, `BannerView`, `TooltipState`, `SnackbarQueue`, `SearchState`) built over `surface-material` and `weave-desktop`. Signals reach the live options of the HTML components in place ([ADR 0032](adr/0032-signals-in-surface-components.md)). Demonstrated in `examples/surface-showcase` (40 families + Chromium E2E UX tests) and `examples/desktop`. |

## From the "Not in the MVP" list

The list is in the [README](../README.md). This table gives the version of each item of the MVP list.

| Item | Version |
|---|---|
| Streaming SSR | Done in v0.9.0 (planned for v0.5, with `<Suspense>`) |
| Server functions | Done in v0.3 |
| True hydration | Done in v0.4 |
| Hot reload and file watch | Done in v0.2: file watch and a full reload. Hot module replacement is after 1.0. |
| Nested layouts | Done in v0.2 |
| Catch-all routes | Done in v0.2 |
| Static generation (SSG, ISR) | SSG done in v0.12.0 (planned for v0.6). ISR is after 1.0. |
| A CSS pipeline | Styles per component: done in v0.13.0 ([ADR 0023](adr/0023-component-styles.md)). A preprocessor and minifying: not planned |
| Static files of the app | Done in v0.2. Hashed names and caching: done in v0.13.0 ([ADR 0022](adr/0022-hashed-static-files.md)) |
| State that islands share | Done in v0.4 |
| Form actions | Done in v0.3 (with progressive enhancement) |
| Middleware | Done in v0.3 |
| `weave upgrade` and `weave issue` | v1.0 |
