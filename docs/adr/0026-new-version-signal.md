# ADR 0026: a signal for a new version of the app

Status: accepted (2026-12-20, [issue 128](https://github.com/chrischeng-c4/weave/issues/128))

## Context

A page that is open when a new version is deployed keeps the old islands ([ADR 0017](0017-hashed-browser-package.md#consequences)). An app on the home screen ([ADR 0025](0025-web-app-manifest.md)) can stay open for days. An island had no way to know that a reload would give a newer app.

## Decisions

### What an app writes

```rust
use weave::Version;

app().version(Version::build())            // or Version::new("2026-12-20.3")
```

```rust
let new_version = weave::new_version(); // ReadSignal<bool>
view! {
    <Show when=move || new_version.get() fallback=|| ()>
        <p>"A new version is there."</p>
    </Show>
}
```

1. **The app turns it on** with `App::version`. Without it, a page gets nothing new and there is no route.
2. **Weave never loads a page again by itself.** A reload loses what the user typed. The app decides what to show and when to reload.

### The version

3. **`Version::build()` is the first 16 hex digits of a SHA-256** over the SHA-256 of the program file of the server and the hash folder of the browser package ([ADR 0017](0017-hashed-browser-package.md)). The same program and package on two servers give the same value. A change of the server alone is found too.
4. **Without the manifest of `weave build`** the value covers the program only. An app that builds its package itself and changes only the package sets `Version::new`.
5. **A change of the content alone,** for example a text file that the server reads at run time, does not change the value of `build()`. Use `Version::new` with a text that changes with the content.
6. **The program is hashed when `App::into_router` or `App::export` runs, one time in a process.** `Version::build()` itself reads nothing.
7. **On Linux the server reads `/proc/self/exe`,** which is the running file, also after the file at its path was replaced. Other systems have no such file without code for each platform. There the server reads the path of `std::env::current_exe`, so a program that is replaced between the start of the process and `into_router` would be counted. A program that is replaced later is not read again.
8. **When the program cannot be read, the version is off:** one message on standard error, no `<meta>`, no route, no panic. There is no other value that is sure to be the same on two equal servers: a time or a random number would tell each page of one server that the other one is new.
9. **`Version::new` takes 1 to 64 ASCII letters, digits and `. _ - + :`.** Another text turns the version off with a message. A static export lists it as a problem. The island accepts the same set.
10. **`App::dev` turns the version off.** The development mode already loads the page again, and a large debug program is not hashed at each start.

### The page and the answer

11. A page has `<meta name="weave-version" content="…">` in `<head>`. A document without `<head>` has none, and its signal stays `false`. An enhanced form changes `<main>` and not `<head>`, and the islands stay those of the old build, so the old value is the right one.
12. `GET /_weave/version.txt` answers with the value, `text/plain; charset=utf-8`, `cache-control: no-store`. The name has an extension because a static host picks the `content-type` by it: a file without one arrives as `application/octet-stream`, and the island would refuse it. The route goes through the middleware of the app and gets the security headers, as each response.
13. **A static export writes the file** `_weave/version.txt` with the same value as its pages. The program of the export is hashed, so the value can change with a build that changes nothing that a reader sees.
14. **The island counts only** an answer with status 200, the type `text/plain`, no redirect, and a text that decision 9 allows, after white space at its ends is removed. A request has a time limit of 10 seconds, with an `AbortController` and a timer. A login page, an error page, a captive portal, a redirect or no network is "no answer".

### The signal

15. **`weave::new_version()` gives a `ReadSignal<bool>`.** It is `false` on the server and at the start. Each call has its own signal, so an island that a form swap brings hydrates with `false`, as the server rendered it. When the answer is already known, the signal becomes `true` in a later task.
16. **All signals of a page share one watcher.** It starts with the first one and ends with the last: the cleanup of the scope takes a signal out. Outside a scope there is no cleanup, and the watcher stays.
17. **When it is `true` it stays `true`,** and the page does not ask again.
18. A page without the `<meta>` element never asks.

### When the page asks

19. When the page is visible: five minutes after the last question. When the page becomes visible again: at once, when the last question is one minute old or more. While the page is hidden, never. A page that comes back from the back/forward cache is a page that becomes visible.
20. **Three answers in a row with the same other version,** 30 seconds apart, make the signal `true`. An answer with the version of the page starts the count again, and another version starts it with that one. No answer changes nothing. While the count runs, the page asks again after 30 seconds, also after it was hidden. The count stays while the page is hidden.
21. The rules are a pure function in `crates/weave/src/new_version.rs`: it takes the time, the version of the page and the answer. The native tests call it.

### Tests in a browser

22. The browser tests add a script over the DevTools protocol, with a new method of the test-only crate `weave-browser-test`. It replaces `Date.now` and the long timers of `setTimeout` with a clock that the test moves, and it lets the test set `document.visibilityState`. Its count of timers leaves out the one of the 10 seconds time limit. So no test waits 30 seconds, and `weave` has no option or function for tests. The back/forward cache, the requests and the DOM are real.

## What an app must do

- **Let `/_weave/version.txt` pass** a middleware that asks for a login, when the signal must work for a page whose session ended. The browser sends the cookies, and a redirect counts as no answer.
- **Check the policy.** `connect-src` of `Csp` allows the same origin at the start.
- **Check the caches.** A CDN that keeps the file delays the signal. A cache that keeps a page keeps its old version: the signal becomes `true`, and a reload gives the same page until the cache ends.

### Older browsers

The package that `weave build` makes already needs the WebAssembly reference types: Chrome 96, Firefox 79 or Safari 15 ([webassembly.org](https://webassembly.org/features/)). `new_version` asks for nothing newer: `AbortController` came with Chrome 66, Firefox 57 and Safari 12.1, and the `cache` option of a request with Chrome 64 ([MDN compatibility data](https://github.com/mdn/browser-compat-data)).

`AbortSignal.timeout` is newer: Firefox 100, Safari 16, and Chrome 103, at first with another error name and complete with 124. The first code used it. In a browser without it, the call threw an exception through the WebAssembly code, which does not run cleanup on the way out. So Weave does not use it, and a browser test removes it from the page. Browsers older than the three above were not tried.

## Where the island goes

The line is an island, and a page with an island loads the loader script and the WebAssembly file. In `_layout.rs` it gives both to every page, also to pages that had none. The example, `examples/guide`, has it on `/search` only, which has an island already.

## Limits

- **A long mix of two versions,** for example a slow canary or an update of one server at a time that takes more than a minute, can give `true` on a page before the roll-out ends, and a page of the new version can see the old one. A reload is always safe to offer.
- **The signal says "another version",** not "a newer one". After a rollback it is `true` on the pages of the version that was rolled back.
- **A page of the old version that gets its first island from a form answer of the new one** runs the new islands with the old value and then sees `true`.

## Alternatives

- **A service worker.** It is more code in each app and it can keep an old app alive ([issue 121](https://github.com/chrischeng-c4/weave/issues/121)).
- **An event stream** ([ADR 0019](0019-server-sent-events.md)). It keeps a connection open for each page, and a static host cannot do it.
- **The `etag` of the loader script.** It does not find a change of the server, and a static host picks its own tags.
- **Loading the page again by itself.** It loses what the user typed.

## Consequences

- `weave` has the new items `App::version`, `Version` and `new_version`. There is no new dependency.
- An app without `App::version` sends the same bytes as before, and an app that does not call `new_version` has none of its code in the `.wasm` file that `weave build` ships: for `examples/hello`, a release build with `wasm-opt` had 266,058 bytes before this work and 266,055 after, with the same imports and exports. The rest differs in hashes of names and in their order. The file that Cargo writes, before wasm-bindgen, is about 9 kB larger: it has the descriptions of the new browser bindings, which wasm-bindgen removes.
