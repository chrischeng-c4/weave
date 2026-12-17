# ADR 0011: server functions and progressive form enhancement

Status: accepted (2026-12-14)

## Context

[ADR 0006](0006-forms-and-origin-check.md) added HTML form actions that work without JavaScript.
Two gaps remained:
1. Submitting a form still triggered a full page reload, even when JavaScript was available.
2. An island that needed to call server-side Rust logic had to define a hand-written axum route, serialize JSON manually, and wire `fetch` and error handling by hand.

## Decisions

### Server functions (`#[server]`)

1. **One `async fn` generates both sides.** `#[server]` (in `weave-macros`) requires an `async`, non-generic function returning `Result<T, ServerFnError>` with plain identifier arguments.
   - Under `cfg(feature = "ssr")`, it keeps the function body and emits a hidden `__weave_server_fn_<name>()` helper returning `ServerFnRoute`.
   - Under `cfg(not(feature = "ssr"))`, it replaces the body with a client stub that serializes arguments as JSON and calls `weave::server_fn::call`.
2. **Default endpoint and optional custom path.** `#[server]` mounts at `POST /_weave/fn/<name>`. `#[server(path = "...")]` overrides the suffix or sets an explicit absolute path.
3. **Auto-registration via `weave-build`.** `weave_build::generate()` scans `src/server/` and route/island modules for `#[server]` functions and registers each generated `ServerFnRoute` on `App` via `App::server_fn` inside `app()`.
4. **Optional `PageRequest` access.** If the first parameter has type `PageRequest`, the macro omits it from the client signature and injects the server request at runtime. Server functions can therefore read `request.state()`, `request.extension()`, `request.cookie()`, headers, and query parameters.
5. **Same security and runtime envelope as actions.** Each `POST /_weave/fn/<name>` runs inside `App::middleware` and `Security` layers:
   - enforces `Security::check_origin` (403 JSON error on failure);
   - requires `content-type: application/json` (415 otherwise);
   - enforces `App::body_limit` (413) and `App::timeout` (408 on slow body, 500 on slow handler);
   - catches panics (500) and always sets `cache-control: no-store`.
6. **Browser `fetch` client.** On `wasm32`, `server_fn::call` reads `<meta name="weave-base-path">`, prepends it to the endpoint path, sends `POST` with `credentials: "same-origin"` and `content-type: application/json`, and decodes either `R` or `ServerFnError { status, message }`.

### Progressive form enhancement (`App::enhance_forms`)

7. **On by default, zero-JS fallback preserved.** `App::enhance_forms(true)` is the default. With JavaScript off, standard `<form method="post">` submits directly to the page `action` as before.
8. **Emitted only when needed and CSP-hashed.** The server scans rendered HTML for an enhanceable `<form method="post">` (skipping `GET` forms, `multipart/form-data`, and forms with `data-weave-reload`). Only when one is present does the server emit the small inline enhancement script, and `Csp` hashes it automatically like every other inline script.
9. **In-place updates for 303 and 422.** When JavaScript is on, the script intercepts same-origin `application/x-www-form-urlencoded` POST forms, prevents concurrent double submits, and posts with `fetch(..., { credentials: "same-origin", redirect: "follow" })`.
   - For an HTML response (including a followed 303 redirect or a 422 validation view), it parses the HTML with `DOMParser`, updates `document.title`, pushes the redirected URL with `history.pushState` when same-origin, and swaps `<main>` (or `<body>` children, stripping scripts) in place without a full page reload.
   - `popstate` reloads the page so Back/Forward stays consistent.
   - Islands follow the swap (amended 2026-12-18, [issue 38](https://github.com/faberline/weave/issues/38)). The script fires `weave:before-swap` and `weave:after-swap`; the islands of the old region are unmounted and the ones of the new region are mounted. See [architecture](../architecture.md#islands-after-a-form-swap).
   - An answer can bring the first island to a page. The POST is already sent then, so a full navigation would post again or read a one-time flash twice. The script loads the browser package instead. For this, a page with an enhanced form in an app with islands has the hash of the loader and `'wasm-unsafe-eval'` in its `script-src`.
10. **Opt-out at form or app level.** Add `data-weave-reload` to one form to force a full navigation, or call `App::enhance_forms(false)` to disable the script app-wide. With `enhance_forms(false)` and no islands, a page sends no JavaScript.

## Alternatives

- **Require islands for all mutations.** That forces WebAssembly onto simple CRUD pages that need no client state. Progressive form enhancement keeps zero-WASM pages fast and resilient.
- **Form-data encoding for `#[server]`.** JSON matches structured Rust types via `serde` cleanly and maps directly to `application/json` checks.
- **Full-document DOM morphing library.** Swapping `<main>` keeps the inline script tiny, dependency-free, and easy to audit under CSP.

## Consequences

- `#[server]` functions cannot be generic and cannot return streaming responses or set custom `Set-Cookie` headers directly (use a form `action` or an `App::merge` route when cookie mutation is required).
- Swapping `<main>` replaces DOM nodes inside `<main>` on form submission. An island inside `<main>` starts again after a swap. Place an island outside `<main>` when its state must stay.
- A `<main>` inside an island is not supported: the script would replace DOM that the island owns.
- Browser tests in `examples/todos/tests/browser.rs` verify both the JS-off path and the enhanced no-reload path under CSP.
