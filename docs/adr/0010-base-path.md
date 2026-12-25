# ADR 0010: subpath hosting with `base_path`

Status: accepted (2026-12-14)

## Context

An app often sits behind a reverse proxy under a subpath such as `/app`, not at `/`.
A common proxy rule (for example GKE `HTTPRoute` with `ReplacePrefixMatch: /`) strips the prefix before forwarding the request to the server.
In that setup, the server still sees `/` and `/tasks`, while the browser must request `/app/_weave/...`, follow redirects to `/app/...`, and post server functions to `/app/_weave/fn/...`.
Local testing without a reverse proxy needs the same URLs while the server itself accepts `/app/...`.

## Decisions

1. **Two explicit modes on `App`.**
   - `App::base_path("/prefix")` sets the external URL prefix and keeps server routes mounted at `/`. Use this behind a proxy that strips the prefix.
   - `App::base_path_nested("/prefix")` sets the same external URL prefix and nests the axum router under `/prefix` with `Router::nest_service`. Use this when no proxy strips the prefix, such as in local development or integration tests.
2. **Strict prefix normalization.** `base_path::normalize` trims whitespace and leading or trailing slashes, turning `""` or `"/"` into `""` and `"app/"` into `"/app"`. A prefix containing ASCII control characters, whitespace, `\`, `"`, `'`, `<`, `>`, `?`, or `#` panics at startup so it cannot break HTML attributes, script literals, or `Location` headers.
3. **Request helpers for app links.** `PageRequest::base_path()` returns the normalized prefix (`""` or `"/prefix"`). `PageRequest::href(path)` prepends it to app-relative paths starting with a single `/` and leaves full URLs (`https://...`), protocol-relative URLs (`//...`), fragments (`#...`), and queries (`?a=1`) unchanged.
4. **Automatic prefixing of framework URLs.** When a base path is set, the server prefixes:
   - browser package assets (`{base_path}/_weave/<app>.js` and `.wasm`);
   - the development reload event stream (`{base_path}/_weave/dev/events`);
   - internal `PageResult::Redirect` targets (`PageResult::ExternalRedirect` stays unchanged);
   - `Site` URLs in metadata (canonical, alternates, share images), `/sitemap.xml`, and `/robots.txt`.
5. **Browser discovery via `<meta name="weave-base-path">`.** When `base_path` is non-empty, the server injects `<meta name="weave-base-path" content="/prefix">` into `<head>`. Browser-side `#[server]` calls read this tag to target `{base_path}/_weave/fn/<name>` without hardcoding a deployment prefix into the WebAssembly bundle.

6. **The home page keeps its `/` (2026-12-25, issue 213).** Below a prefix, a path that starts with one `/` is the prefix followed by the path, the home page included: `/` gives `/prefix/`, `/?q=1` gives `/prefix/?q=1` and `/#top` gives `/prefix/#top`. `PageResult::Redirect`, `PageRequest::href`, `join_base_path` and the browser functions follow the same rule.
   - `join_base_path` gives `/prefix` for an empty path, which names no page. A query or a fragment without a path, a relative path and an external URL do not change.
   - `/prefix/` is inside the `scope` of the web app manifest, and a proxy that routes only `/prefix/*` serves it. `/prefix` is neither.
   - `base_path_nested` serves `/prefix` and `/prefix/`, with and without a query.
   - A proxy that strips the prefix must forward `/prefix/?q=1` as `/?q=1`. `Router::nest` of axum is not such a proxy: it has no route for `/prefix/`.

## Alternatives

- **Infer the prefix from `X-Forwarded-Prefix`.** Proxy headers vary and are easy to spoof when misconfigured. An explicit setting on `App` is deterministic and matches how `Site` refuses to trust the `Host` header.
- **Always nest the router.** That breaks behind proxies configured with `ReplacePrefixMatch: /`, which forward stripped paths. Keeping external-prefix mode as `base_path` and nesting as `base_path_nested` covers both topologies cleanly.
- **Compile the base path into the WASM bundle.** One build could not be deployed under two different paths. Reading `<meta name="weave-base-path">` at runtime keeps the WASM artifact path-independent.

## Consequences

- Pages must use `request.href("/...")` for `<a href>` and `<form action>` when the app may run under a subpath. A layout gets no request, so it cannot call `request.href`: it can name a file of `public/` with `asset("/...")`, which adds the prefix, but a link or a form action has to be written by a page, or by a function that the page calls with its request. [Issue 239](https://github.com/chrischeng-c4/weave/issues/239) is about a layout that knows the request. `PageResult::Redirect` does not need `request.href` because the server prefixes it automatically.
- `App::merge` routes (such as `weave_surface::assets_router()`) are nested automatically under `base_path_nested`.
- If a document has no `<head>`, `<meta name="weave-base-path">` is not written, and browser `#[server]` calls fall back to root-relative `/_weave/fn/<name>`.
