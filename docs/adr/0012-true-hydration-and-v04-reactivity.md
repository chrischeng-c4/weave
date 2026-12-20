# ADR 0012: true hydration, reactive control flow, and shared island state

Status: accepted (2026-12-14)

## Context

In earlier versions of Weave, mounting an island cleared `<weave-island>` with `innerHTML = ""` and rebuilt its DOM from scratch.
Rebuilding destroyed node identity, dropped user focus and typed input text during startup, and caused visible flicker.
Islands also lacked reactive conditional rendering (`<Show>`), keyed list reconciliation (`<For>`), and a way to share reactive state across separate islands on the same page.

## Decisions

1. **SSR comment-marker protocol.** `weave_view::render` emits HTML comment anchors so the browser can locate dynamic regions without extra wrapper elements:
   - `<!--weave:s-->...<!--/weave:s-->` wraps the active branch of `<Show>`.
   - `<!--weave:f-->...<!--/weave:f-->` wraps `<For>`, with `<!--weave:k:<key>-->...<!--/weave:k-->` around each item (keys are escaped for HTML comments).
   - `<!--weave:t-->` separates adjacent `View::Text` or `View::Dynamic` nodes inside an island so the HTML parser does not merge them into one `Text` node.
   - Inside raw or RCDATA elements (`textarea`, `title`, `script`, `style`), where comments parse as literal text, the renderer suppresses all markers.
2. **Cursor-based true hydration.** `mount_islands` and `mount_islands_with_handles` walk existing child nodes inside `<weave-island>` with a `Cursor`:
   - Static elements and text nodes are verified and reused in place; static attributes are left untouched.
   - Reactive text nodes, reactive attributes, event listeners, and deferred `on:mount` hooks attach directly to the existing DOM nodes.
   - When an SSR dynamic text node was empty (so the HTML parser created no `Text` node), the cursor inserts a `Text` node at that position and binds the effect to it.
   - Node identity, focus, and text typed before WASM loaded stay intact.
3. **Graceful fallback on mismatch or empty container.**
   - If `<weave-island>` has no children (for example, created dynamically in the browser), the runtime builds DOM directly in one pass.
   - If the server HTML does not match the view tree (`HydrationMismatch`), the runtime disposes the partial reactive scope, detaches any listeners attached so far, drops unrun mount hooks, clears `innerHTML`, and builds fresh DOM in a new scope.
4. **Reactive `<Show>` and `show()`.** `<Show when=... fallback=...>` and the factory helper `show(when, then, fallback)` hydrate the active branch between `<!--weave:s-->` and `<!--/weave:s-->`. When `when` changes, the inactive branch's reactive scope, listeners, and DOM nodes are disposed, and the new branch mounts in a fresh scope before the closing comment marker.
5. **Keyed `<For>` reconciliation.** `<For each=... key=... children=.../>` hydrates each server-rendered item between its `<!--weave:k:...-->` markers. When the source list changes, the reconciler reuses existing keyed items and their DOM nodes in place, moves nodes to match the new order, creates scopes and DOM only for new keys, and disposes removed keys. [ADR 0024](0024-keyed-list-items.md) changes this: `children` gets a signal of the item, a new value under the same key is shown, and the focused item does not move.
6. **Cross-island `shared_signal`.** `weave_reactive::shared_signal(key, init)` stores signal IDs in a thread-local map keyed by `(&'static str, TypeId)` outside any individual island `Scope`.
   - In `wasm32`, two islands calling `shared_signal` with the same key and type share the same signal for the life of the page; unmounting one island does not invalidate the signal for another.
   - On the server, `weave_view::render_with_head` wraps rendering in `weave_reactive::with_shared_scope`, isolating each render's registry and removing its signals when rendering finishes or unwinds so state never leaks across requests.

## Alternatives

- **Keep `innerHTML = ""` rebuild on mount.** Simple, but destroys focus, input state, and custom element state during hydration.
- **Attribute-based hydration IDs (`data-hk="1-2"`).** Adds attributes to every element and increases HTML size. Comment markers appear only at dynamic boundaries (`Show`, `For`, and adjacent text inside islands).
- **Store shared state in `window` or serialized props.** Requires manual JS interop or re-serialization. A thread-local `(&'static str, TypeId)` registry keeps shared state type-safe and zero-serialization inside WASM.

## Consequences

- An island must render the same initial structure on the server and on first hydration; nondeterministic output triggers the fallback rebuild.
- `shared_signal` keys are `&'static str` plus `TypeId`. Two islands using the same string key with different Rust types get two distinct signals.
- Because `with_shared_scope` clears shared signals after each SSR render, server-side mutations to a `shared_signal` during one request never affect another request.
