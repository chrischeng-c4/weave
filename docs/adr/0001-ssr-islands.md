# ADR 0001: Server rendering with islands

Status: accepted (2026-11-29)

## Context

Weave is a Rust web framework in the style of Next.js.
A Rust framework that hydrates the whole page must send the whole app to the browser as WebAssembly.
That file is large, and most pages have little or no interactive content.

## Decisions

1. **Islands.** The server renders the whole page. Only a function with `#[island]` runs in the browser.
   A page without an island sends no JavaScript and no WebAssembly.
2. **One crate, two builds.** An app compiles once for the server (feature `ssr`) and once for `wasm32` (feature `hydrate`).
   Route files compile only for the server, so their dependencies do not reach the browser.
3. **A `view!` macro.** Components are Rust functions. The macro has an HTML-like syntax and is parsed with `rstml`.
4. **File-system routes.** A build script reads `src/routes` and `src/islands` and writes the route table and the island table.
   A build script is used, not a procedural macro, because Cargo can track the files it reads.
5. **Own renderer and signals.** The view tree, the HTML renderer and the signals are part of weave. Weave does not wrap another framework.
6. **Signals live only in islands.** A page is an `async fn` and returns a view that is `Send`.
   The renderer runs each island synchronously in its own scope, so a signal never crosses an `.await`.
7. **Mount by replacement (MVP).** In the browser, an island builds new DOM nodes and replaces the server HTML of that island.
   The output is the same, so the page does not change visibly. Reuse of the server nodes is future work.
8. **`axum::serve`, not `server-http`.** The `server-http` crate of `faberline/core` brings TLS, h2c and the service lifecycle.
   Each app that uses weave would get those dependencies. Weave returns an `axum::Router`, so an app can serve it with `server-http` when it needs to.

## Consequences

- Island props must implement `Serialize` and `Deserialize`, because they go to the browser as JSON.
- An island cannot receive children or closures from a page.
- State is not shared between two islands in the MVP.
- The CLI must build the app twice and run `wasm-bindgen` between the two builds.
