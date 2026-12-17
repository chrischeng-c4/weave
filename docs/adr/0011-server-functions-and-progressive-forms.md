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
8. **Emitted only when needed and CSP-hashed.** On pages without islands the server scans rendered HTML for an enhanceable `<form method="post">` (skipping `GET` forms, `multipart/form-data`, and forms with `data-weave-reload`). Only when one is present does the server emit the small inline enhancement script, and `Csp` hashes it automatically like every other inline script.
9. **In-place updates for 303 and 422.** When JavaScript is on, the script intercepts same-origin `application/x-www-form-urlencoded` POST forms, prevents concurrent double submits, and posts with `fetch(..., { credentials: "same-origin", redirect: "follow" })`.
   - For an HTML response (including a followed 303 redirect or a 422 validation view), it parses the HTML with `DOMParser`, updates `document.title`, pushes the redirected URL with `history.pushState` when same-origin, and swaps `<main>` (or `<body>` children, stripping scripts) in place without a full page reload.
   - `popstate` reloads the page so Back/Forward stays consistent.
10. **Opt-out at form or app level.** Add `data-weave-reload` to one form to force a full navigation, or call `App::enhance_forms(false)` to disable the form script app-wide.

### Island ownership after a form submission (2026-12-17)

The enhancement script replaces `main` or the body. This can detach an
island without releasing its scope and leave the new nodes without listeners.
When the rendered page contains any islands, use ordinary browser navigation
from the first POST. A 422 or followed 303 then loads the new page and its
own browser package. No retry or second GET is needed to mount the islands.
Client-only state resets on navigation. If a plain page can lead to islands,
mark the originating form with `data-weave-reload` because the server cannot
know the result of an action when rendering its form.

## Alternatives

- **Require islands for all mutations.** That forces WebAssembly onto simple CRUD pages that need no client state. Progressive form enhancement keeps zero-WASM pages fast and resilient.
- **Form-data encoding for `#[server]`.** JSON matches structured Rust types via `serde` cleanly and maps directly to `application/json` checks.
- **Full-document DOM morphing library.** Swapping `<main>` keeps the inline script tiny, dependency-free, and easy to audit under CSP.

## Consequences

- `#[server]` functions cannot be generic and cannot return streaming responses or set custom `Set-Cookie` headers directly (use a form `action` or an `App::merge` route when cookie mutation is required).
- An island anywhere in the document makes a standard POST navigate, even if it sits outside `<main>`. To keep client-only state during a mutation, call a `#[server]` function from the island.
- [Todo tests](../../examples/todos/tests/browser.rs) exercise plain forms with and without JavaScript under CSP. [Island tests](../../examples/hello/tests/v04_browser/forms.rs) cover repeated validation failures, redirects and a form that introduces the first island.
