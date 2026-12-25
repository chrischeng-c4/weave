# ADR 0019: server-sent events in islands

Status: accepted (2026-12-20, [issue 32](https://github.com/chrischeng-c4/weave/issues/32))

## Context

A page often shows data that changes on the server: the progress of a job, a log, a notification. Each island had to use `web_sys::EventSource` itself: add the base path, keep the connection state, keep the closures alive and close the connection when the island goes away. That is easy to get wrong.

## Decisions

### What an island writes

```rust
let (lines, set_lines) = signal(Vec::<String>::new());
let feed = event_source("/api/jobs/7/events")
    .on("message", move |event| set_lines.update(|all| all.push(event.data().to_owned())))
    .on("done", move |event| { /* event.json::<Summary>() */ });
let state = feed.state(); // ReadSignal<SourceState>
```

1. **`event_source(path)`** gives an `EventSource` and opens the connection in the browser. On the server it has the same signature, opens nothing, never calls a handler and keeps the state `Connecting`. So the island needs no `cfg`, and the first render on the server and in the browser agree.
2. **`on(name, handler)`** adds a handler for every event of that name. The name of an event without `event:` is `message`. A handler gets each event. A signal of the last event would lose events inside a `batch`. A handler that is added later misses the events before it.
3. **The handler gets a `SourceEvent`.** `data()` is the text, with the lines of `data:` joined by a line feed. `id()` is the last `id:` of the stream, so an event without one has the ID of an earlier event. `json::<T>()` reads the data as JSON and returns an error. It does not panic.
4. **`state()`** is a `ReadSignal<SourceState>`: `Connecting`, `Open` or `Closed`.
   - When the connection breaks, the browser connects again by itself and sends `Last-Event-ID`. The state is `Connecting`.
   - When the server answers with an error status, with 204 or with another content type, the browser gives up for good. The state is `Closed`.
   - When the browser does not take the URL, the state is `Closed`. Weave writes that in a later task: the island can still be hydrating, and the server wrote `Connecting`.
5. **Weave does not try again after `Closed`.** The browser does not say which status it was, so Weave cannot tell a server that restarts from a user who is signed out. `reopen()` connects again when the app decides so.
6. **`reopen()` makes a new connection.** It closes the old one first, so there are never two. A new connection has no `Last-Event-ID`. To continue, keep `event.id()` and close and open a source with it in the URL, or let the server send the current state first.
7. **`close()` ends the connection.** A second call does nothing. `reopen()` opens it again.

### Lifetime

8. **The scope owns the connection.** `event_source` registers an `on_cleanup`. The unmount of the island closes the connection, also when a form swap or a late part of a streamed page removes the island. A branch of `<Show>` and an item of `<For>` close theirs when they go away.
9. **No handler runs after `close()` or after the cleanup,** also not for an event that the browser had already queued.
10. **A handler may call `close()` and `reopen()` and may cause the unmount of its own island.** The closures that are running are freed after they return. A signal that belongs to the unmounted scope is gone then: do not write it later in the same handler.
11. **After the cleanup the value does nothing.** `close()` and `reopen()` have no effect.
12. **Outside a scope,** for example in an event listener, there is no cleanup. The connection stays until `close()`. The handlers stay also after `close()`, because `reopen()` needs them.
13. **A page that the browser keeps holds no connection.** A browser keeps a page that the reader leaves, to show it again (the back/forward cache), and Chromium keeps its `EventSource` open there. Firefox does not keep a page with an open `EventSource`: it loads it again after "back" ([ADR 0029](0029-browser-qualification.md)). With HTTP/1.1, after six such pages the next page did not load at all. So a source closes on `pagehide` when the browser keeps the page, and connects again on `pageshow`. It is a new connection, as with `reopen()`: it has no `Last-Event-ID`. A source that the app closed, or that the server refused, stays closed.

### The URL

14. A path with one leading `/` gets the base path of [ADR 0010](0010-base-path.md). A `#[server]` call uses the same code. Another URL, such as `https://…`, `//host/…` or a relative path, stays as it is.
15. The browser sends the cookies to the same origin. There is no option for credentials to another origin.

### The server

16. **There is no new API.** An app mounts a route that returns `axum::response::sse::Sse` with `App::merge`. The compression of Weave leaves event streams as they are, so each event arrives at once. `App::timeout` limits page functions, so it does not end a stream. Tests prove both over a real connection, with `base_path` and with `base_path_nested`.

## What an app must do

- **Check who asks.** The route is an endpoint of its own. A stream lives longer than the check at its start: end it when the session ends.
- **Send a first byte when the stream opens,** for example a comment. Firefox fires `open` only with the first byte of the body, so `state()` stays `Connecting` until then; Chromium fires it with the headers (measured on 2026-12-25 in Firefox 162).
- **Use keep-alive comments,** and an `id` with `Last-Event-ID`, so that a new connection continues where the old one ended.
- **End the streams at shutdown.** An app that serves itself with a graceful shutdown waits for each open event stream. End the streams when the shutdown starts.
- **Count the connections.** With HTTP/1.1 a browser opens about six connections to one host, over all tabs. Use HTTP/2 at the proxy. Use one source for several islands: one island reads it and writes a `shared_signal`.
- **Check the proxy and the platform.** A proxy that buffers holds the events back. A platform can have a time limit for a request.
- **Allow another origin in the policy.** `connect-src` of `Csp` allows the same origin. For another one, use `Csp::new().source("connect-src", …)`.

## Alternatives

- **A signal of the last event.** It loses events inside a `batch`.
- **Try again after `Closed`.** It would hammer a server that refuses a signed-out user.
- **WebSocket.** The browser only listens in these cases. Server-sent events are plain HTTP, and the browser reconnects by itself.
- **`fetch` with a stream.** It gives the status and more options, but Weave would have to parse the stream and reconnect itself.

## Consequences

- `weave` has the new items `event_source`, `EventSource`, `SourceEvent` and `SourceState`. They add no dependency. An app that does not use them does not have their code in its `.wasm` file.
- `EventSource` is a handle that can be cloned. All copies are the same connection.

Not in this work: WebSocket, sending data to the server over the connection, a broadcast helper on the server, and one shared connection for all tabs.
