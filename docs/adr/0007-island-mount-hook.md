# ADR 0007: a DOM node hook, cleanups and unmount for islands

Status: accepted (2026-12-12)

## Context

An island could not reach the DOM node of one of its elements.
Code that draws on a `<canvas>`, or that wraps a library with its own node, needs that node.
The browser also never removed an island: its scope and its listeners lived as long as the page.
A page that Weave loads again from the server needs no unmount, but an app that removes an island by itself does.

`weave` and `weave-view` must stay free of any component library. They give a hook, not a bridge.

## Decisions

1. **`Element::on_mount`.** `el("canvas").on_mount(|node| …)` registers a function that receives the node as `DomElement`.
   In the browser `DomElement` is `web_sys::Element`. Use `JsCast::dyn_into` to reach `HtmlCanvasElement`.
2. **`on:mount` in `view!`.** `<canvas on:mount=move |node| …>` expands to `.on_mount(…)`.
   The name follows `on:`. No DOM event is called `mount`, so no event is lost.
3. **When it runs.** Once, in the browser, after the whole island is built and connected to the document.
   It runs inside the reactive scope of the island, so an `effect` or a cleanup made there belongs to the island.
   Hooks run in the order of the elements in the document: a parent before its children.
4. **`on_cleanup(f)`**, in `weave-reactive`. It registers `f` on the running scope or effect.
   - It runs once, synchronously, newest first, when the scope is disposed. The cleanups of the effects inside the scope run in the same order.
   - Dispose first stops every effect of the scope, nested ones too. Then the cleanups run, then the signals and effects are removed.
     A write to a signal in a cleanup does not run an effect that is about to go, so it cannot make a cleanup that nobody runs.
     Signals are still readable and writable in a cleanup, and effects of other scopes still react.
   - An effect stops its nested effects and runs its cleanups before each new run.
   - Outside a scope or an effect, `f` is dropped and never runs.
5. **Unmount.** `mount_owned(view, parent)` and `mount_islands_with_handles(entries)` give `Mounted` values. `Mounted::unmount()`:
   1. disposes the scope: the effects stop, the cleanups run while the nodes are still in the document, then the signals and effects are removed;
   2. removes the event listeners;
   3. removes the nodes.

   A second call does nothing. `mount_islands`, which the start function calls, keeps the old behavior: the islands stay for the life of the page.
6. **No `pagehide` handler.** The browser can restore a page from its back-forward cache. A handler would leave a live page without its listeners.
7. **The server.** `on_mount` drops the function, like `on` does. `DomElement` has no value on the server, so code that uses the node is behind `cfg(target_arch = "wasm32")`. The HTML does not change.

## Consequences

- The closures of the listeners are freed one tick after `unmount`, so an `unmount` call from an event handler is safe.
- An app that wants to unmount an island by itself calls `mount_islands_with_handles` in its own code. The generated start function does not keep handles.
- The `weave-surface` bridge can be built on `on:mount` and `on_cleanup` without a change to `weave` or `weave-view`.
- Not included: true hydration, reactive conditions and keyed lists. An island that appears or goes away inside a view is not unmounted by itself.
