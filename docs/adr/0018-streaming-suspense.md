# ADR 0018: streaming SSR with `<Suspense>`

Status: accepted (2026-12-19, [issue 31](https://github.com/chrischeng-c4/weave/issues/31))

## Context

A page function had to load all its data before the server could send the first byte. One slow query held back the whole page.

## Decisions

### What the app writes

1. **`<Suspense fallback=view content=future/>`** in a page or a layout, with an optional `error=view`. `content` is a future on the server that gives a view, or a `Result` of a view and an error. Import `weave::{Suspense, SuspenseProps}`. `fallback` and `error` take a view, an element or text. `view!` fills in `error` when a tag `Suspense` or `weave::Suspense` has none. A component of the app with the name `Suspense` needs its path in the tag, for example `<components::Suspense/>`.
2. **The page function still decides the answer.** The status, the headers, the cookies, a redirect, a 404 and the `Head` items come from the page function. They cannot change when the first byte is sent. So content that search engines need, and everything that decides the status, stays out of a boundary. A `Head` in the content or the error view of a boundary is reported on the standard error stream and not written, also when the content was ready at once. So the `<head>` does not depend on timing.
3. **Some places hold no boundary.** Inside an island, inside the fallback of another boundary, inside `<head>` and inside an element whose content is text (`title`, `textarea`, `script`, `style`), a `<Suspense>` writes only its fallback. Its content does not run. The server reports it, except for a boundary inside a fallback.
4. **A boundary cannot stand between a table and its cells.** The HTML parser moves an unknown element out of `table`, `tbody`, `tr` and `select`. Put the boundary around the whole element.

### What the server sends

5. **Each boundary is polled one time before the answer starts.** When all are ready, the answer is one document.
6. **Otherwise the server sends the document up to `</body>`,** with the fallbacks and the scripts. Then it sends each part when it is ready, in the order in which they finish, and `</body></html>` at the end. The boundaries run at the same time. The content of a part can have boundaries itself: each of them is polled one time before the part is written.
7. **A boundary is `<weave-suspense>` with `display:contents`,** also when its content was ready at once. A boundary that waits has `data-weave-id` and `aria-busy="true"`. Both are removed when its content is in place. The ID is different for each answer, so a part of an old answer cannot fill a boundary of a new one. A late part is `<weave-part hidden data-weave-id>` and a short script that moves its nodes into the boundary. When there is no boundary with that ID, the script removes the part.
8. **Without JavaScript the content is still there.** At the end of the page, a `<noscript>` style hides the fallbacks that wait and shows the parts. The parts are at the end of the page, in the order in which they finished.
9. **`App::streaming(false)`** waits for all boundaries and sends one document. It is on at the start.
10. **A HEAD request and a client that goes away stop the work.** The server drops the futures of the boundaries. A HEAD request never waits for them.

### Where the work runs

The futures do not run inside the body of the response. A client that reads slowly, or not at all, would then stop them: they would hold their resources past the time limit, and good content would count as too late.

- The first poll of each boundary runs in the request, as the page function does.
- A boundary that is not ready then moves to one task of its own for the answer. The task runs all of them, also the nested ones, and writes each part. It does not wait for the client.
- A part that is written waits in memory until the client reads it. It cannot time out any more.
- When the body is dropped, the task is stopped, and every future with it.

### Failure

11. **The limit of `App::timeout` counts from the start of the request** for all boundaries. An error, a panic or a timeout shows `error`, or a short built-in text. A panic can happen in the future or while the content is written, for example in an island. Both cases are the same, whether the content was ready at once or not: what was written of the content is taken back. When the `error` view panics too, the built-in text shows. A boundary inside an `error` view that replaces content which panicked while it was written shows its fallback. When a boundary holds the whole `<html>` element and its content panics, the error document does not have the `Head` items of the page. The reason goes only to the standard error stream. The status stays as it was sent, and the other parts still arrive. With `App::timeout(None)` there is no limit.

### Policy, islands and forms

12. **The script of a part is the same text for each part,** so the policy has one more hash and no `'unsafe-inline'`. The `<noscript>` style has a hash in `style-src`. The policy is sent before the late parts exist: an inline `<script>` or `<style>` in a late part is blocked, unless the same text is in the first part, and the server reports it. It reports only what the policy blocks: not with `report_only()`, and not when `Csp::source` allows the text. When it cannot tell, for example with a nonce, it says that the policy can block it. With `Csp::strict_style_attributes()`, the page has the rule `weave-suspense{display:contents}` in a `<style>`, as for islands.
13. **The loader of the islands has `async` on a page that streams,** so the islands of the first part start before the last part arrives. A late part can bring the first island, so the policy allows the loader from the start. The part then has the text of the loader in `data-weave-loader`, and the script of the part adds it. `window.__weaveLoader` makes sure that only one loader is added, also when an enhanced form brings an island in the meantime.
14. **The move fires `weave:before-swap`** on the part and on the boundary, and `weave:after-swap` on the boundary, as a form swap does. The islands that were mounted in the fallback are unmounted, and the ones of the part are mounted. `mount_islands` skips an island inside a `<weave-part>`, so an island is never mounted two times, also when the WebAssembly starts between the part and its script.
15. **A page that streams has the form script** when `App::enhance_forms` is on. A late part can bring the first form, and the policy and the scripts are sent before it.
16. **The form script reads the complete answer.** It puts the parts of that answer in their places before it replaces `<main>`, because a script in a parsed document does not run.

### Compression

17. gzip and Brotli send each part when it is written. The compression layer polls the body again after its end, so the body of a streamed page allows that.

## Alternatives

- **Streaming in the order of the document.** It needs no script, but one slow boundary then holds back everything below it.
- **`<template>` for a part.** It accepts any content, also table rows, but its content is never shown without JavaScript.
- **Loading data in islands.** It needs a second request for each part and does not help a reader without JavaScript.
- **The loader in the first part of each page that streams.** It is simpler, but a page without an island would then load WebAssembly.
- **A nonce for the script of a part.** [ADR 0005](0005-security-headers.md) gives the reasons for hashes.

## Consequences

- `View` has one more variant, `View::Suspense`, on the server. A `match` on `View` needs a new arm. In the browser build, `Suspense` is its fallback.
- The form script changed, so its hash changed.
- A reverse proxy that buffers responses holds back the first part. Turn the buffering off for pages that stream.
- A page that sets its own `content-security-policy` must allow the scripts and the style of a streamed page itself.
- An error in a late part cannot change the status. A search engine sees status 200.
- A HEAD request for a page that would stream has no `content-length`.
- **A late boundary runs outside `App::middleware`.** It runs in another task, so a tokio task-local and a `tracing` span do not reach it. Read the value in the page function and move it into the future. The first poll still runs in the request: content that is ready at once sees them, and so does all content with `App::streaming(false)`. Do not depend on it, because the same content can be ready at once in one request and late in the next.
- A slow reader does not stop the work, but the server keeps the written parts in memory until the reader takes them.
- A form that JavaScript sends waits for the whole answer, so it does not show the parts one by one.
- The move of a part connects a custom element two times. An `<iframe>` or a media element in a part can load again.
- There is no live region, so a screen reader does not announce late content. An app adds one where it needs it.

Not in this work: loading data in islands, streaming in the order of the document, and preload hints.
