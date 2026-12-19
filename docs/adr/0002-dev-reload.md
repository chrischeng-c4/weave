# ADR 0002: Reload in `weave dev`

Status: accepted (2026-12-01)

## Context

In the MVP, `weave dev` built the app one time. After each change the developer stopped the server, ran the command again and loaded the page again.
An app is a compiled program: the server and the browser package both come from Cargo. A change always needs a build and a new server process.

## Decisions

1. **The CLI watches the files.** `weave dev` watches `src/`, `public/`, `Cargo.toml` and `build.rs` of the app, with the `notify` crate.
   The flag `--watch` adds a path, for example a crate that the app depends on.
2. **One build for a group of changes.** Changes that are less than 200 ms apart are one change. An editor often writes more than one file for one save.
3. **A failed build keeps the old server.** The developer reads the error in the terminal, and the browser keeps the last page that worked.
4. **A new process for each build.** The CLI stops the server and starts the new binary. Weave does not load code into a process that runs.
5. **A full page reload.** The browser loads the whole page again. The state of the islands is lost.
6. **The server tells the browser.** Each start of the server gets a build number in `WEAVE_DEV_BUILD`.
   The route `/_weave/dev/events` is a stream of server-sent events. It sends the build number one time and stays open.
   A script in each page reads it. When the number is not the number of the page, the script loads the page again.
7. **The development mode is off by default.** Only `WEAVE_DEV_BUILD`, or a call of `App::dev`, turns it on.
   Without it a page without an island has no script, as ADR 0001 says.
8. **A change of a static file only starts the server again.** The server reads the files of `public/` for each request, so there is nothing to build.
   The new build number makes the browser load the page again.
9. **A page that the browser keeps holds no connection.** A browser keeps a page that the reader leaves, to show it again (the back/forward cache), and Chromium keeps its `EventSource` open there. With HTTP/1.1, after six such pages the next page did not load. So on `pagehide`, when the browser keeps the page, the script closes the stream and cancels a retry that waits. On `pageshow` it connects again. The first event of the new stream is the build, so a page that was away during a new build loads again. [ADR 0019](0019-server-sent-events.md), decision 13, does the same for `event_source`.

## Alternatives

- **Hot module replacement that keeps the state.** It needs a way to replace one island in a WebAssembly module that runs, and a way to move its signals. That is a large design, and true hydration (v0.4) changes its base. It is after 1.0 in the roadmap.
- **A WebSocket.** The browser only listens, so the server needs one direction. Server-sent events need no new dependency, and `EventSource` connects again by itself.
- **The CLI as a proxy in front of the server.** The CLI could add the script to each response, so the app would have no development code. The CLI would then need an HTTP server and a way to change HTML responses. A small script in `weave` is simpler.
- **The browser asks at an interval.** It gives more requests and a slower reload than one open stream.

## Consequences

- The build number goes into a script. `App::dev` keeps only ASCII letters, digits, `-` and `_`.
- While the new server starts, the port is closed for a short time. The script tries again after 300 to 500 ms.
- A value of `WEAVE_DEV_BUILD` in production adds the script to every page. The documents say that it must not be set.
- The path from a file change to the reload has no automatic test. The decision "build or only start again" has unit tests, and the server side has an integration test.
- `weave dev` stops its server when it returns or when the terminal sends an interrupt. For another signal the server process can stay.
