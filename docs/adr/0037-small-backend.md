# ADR 0037: a small backend, for the web and for desktop apps

Status: accepted (2026-12-26, proposed 2026-12-26, [issue 245](https://github.com/chrischeng-c4/weave/issues/245), epic [168](https://github.com/chrischeng-c4/weave/issues/168)). Built: only the first item, `App::api` ([issue 249](https://github.com/chrischeng-c4/weave/issues/249), [the guide](../operations/small-backend.md)). The maintainer answered the [questions](#decisions-of-the-maintainer) on 2026-12-26: the other items wait until an app needs them.

> **The built-in backend is for small apps.** Give a large or complex product a backend of its own, and let Weave call it. This is about the backend only: the pages and islands of Weave are meant for large consoles too ([issue 168](https://github.com/chrischeng-c4/weave/issues/168)). [When to move, and how](#when-the-backend-gets-too-large) is below.

## Context

An app can add axum routes with `App::merge`. Such a route has no check of the origin, no time limit, no `App::state` and no `App::body_limit`, and an unknown path below `/api/` gives the 404 page as HTML. The easy way is the way with the fewest checks.

A desktop app has no server. `load` and `write` work there, but `weave::http::Request::send` works only in the browser. So each app writes its own way to its logic, and shares none of it with a web version.

The maintainer decided the direction on 2026-12-25: the logic is **one axum `Router`**. The interface always sends an HTTP request and gets an HTTP answer. Only the way there changes.

What real desktop apps need, in general words:

- **An app with a service in another process.** The window must never wait for it, also not at the start. A request has three outcomes: done, not done, unknown. The service goes on when the window closes, and a newer window meets an older service. Pictures of about 900 KB do not fit JSON.
- **An app that works only with local files.** Its work runs on threads, and it hands bitmaps and tables of up to 1 GB to the screen without a copy. It needs no service, and accepts no async runtime that comes by itself.
- **An app that starts a server for computing** as a child process, which ends with the app. The server can be written in another language. Its answers are streams that can be silent for a long time.

## What an app writes

The types and the calls, one time, for the browser and the desktop:

```rust
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Note { pub id: u64, pub text: String }

pub async fn notes(cancel: Cancel) -> Result<Vec<Note>, HttpError> {
    Request::get("/api/notes").send(&cancel).await?.json()
}
pub async fn add(new: NewNote, cancel: Cancel) -> Result<Note, HttpError> {
    Request::post("/api/notes").json(&new).send(&cancel).await?.json()
}
```

The routes, one time, in plain axum:

```rust
pub fn routes(store: Store) -> Router {
    Router::new().route("/api/notes", get(list).post(create)).with_state(store)
}
async fn create(State(store): State<Store>, Json(new): Json<NewNote>) -> Result<Json<Note>, StatusCode> { … }
```

The screen is an island or the `setup` of a desktop app, and calls them in one way:

```rust
let list = load(|| Some(()), |(), cancel| api::notes(cancel));
let adding = write(api::add).on_done(move |_, _| list.reload());
```

**Only the start is different:**

```rust
// The web: main.rs of the server.
weave::serve(app().sessions(sessions).api(routes(store))).await

// The desktop: one of these, at the top of `setup`.
let backend = Backend::in_app(routes(store)).start();                       // inside the app
let backend = Backend::socket(service()).launch(helper, Life::Own).start(); // a process
let backend = Backend::remote("https://notes.example")?                     // a remote API
    .header("authorization", move || login.bearer()).start();

// The program of the process.
fn main() -> ExitCode {
    // Runs after this process has the lock, so a second one never opens the store.
    weave::backend::serve(service(), async || routes(Store::open().await))
}
fn service() -> Service { Service::new("notes", 4).accepts(3).folder(app_folder()) }
```

## Which way to use

| Your case | Use | What it costs |
|---|---|---|
| **Desktop: work on this computer, results straight to the screen, large or many values** (bitmaps, pages of a PDF, thumbnails, tables, terminal output) | **No backend.** A `std` thread with `Sender`, `LatestSender` or `Notifier` ([ADR 0008](0008-desktop-bridge.md)) | Nothing new |
| Web, small | `App::api` in the program that serves the pages | Nothing new |
| Desktop, small, and the same routes also serve a web version or will move to a process | `Backend::in_app` | One thread, an async runtime, JSON for each call |
| Desktop, medium: the work goes on without the window, or several windows share it | `Backend::socket` | A second program, its start, its end and its versions |
| Large, or data that several people share | A backend of its own. The desktop uses `Backend::remote` | Operating a service. TLS in the app |

**An app that works only with local data, has no web version and will not move to a process gets nothing from `Backend::in_app`.** It would pay a runtime and JSON for a call that is a function call today. It should not use it.

On the web:

| You want | Use |
|---|---|
| A form that works without JavaScript, or sets a cookie | A form action ([ADR 0006](0006-forms-and-origin-check.md)) |
| One call from one island, no other caller | A `#[server]` function ([ADR 0011](0011-server-functions-and-progressive-forms.md)) |
| Paths that also a script, a desktop app or a phone calls; GET; an event stream | `App::api` |
| Routes with rules of their own: a webhook with a signature, another framework, a login of another kind | `App::merge`, which stays as it is |

## Decisions

### A. Routes on the web

1. **A route is written in an axum `Router`, and `App::api(router)` adds it.** The paths are complete, `/api/notes`, so a search finds the route and its call, and the same router works with each transport.

| Option | Why not, or why |
|---|---|
| A file for each route in `src/routes`, with `get` and `post` functions | Only `weave-build` could read it, and only for a web app. The desktop needs a value that it can start. An app with `src/api.rs` would have two things of that name. |
| A macro on each function | A second router beside the one of axum. |
| Better rules for `App::merge` | It would change apps that work: a webhook would be refused, and a long answer cut. |
| **A call on `App` that takes a `Router`** | Nothing new to learn, and it is the value that the desktop needs. |

2. **A handler is a normal axum handler.** `Path`, `Query`, `Json` and `State` are those of axum. Weave adds two values to the extensions of a request: each value of `App::state`, as `Extension<T>`, and the `Sessions` of the app. So a handler reads the login with `sessions.read::<Login>(&headers)`, as [ADR 0020](0020-sessions-and-signed-cookies.md) says. State for a router that also runs on the desktop goes into `with_state`, because there is no `App`.
   - A clone of `App::state` goes into each request, so put large data into an `Arc`. A value of the same type that `App::middleware` put into the request stays: it is about this request.
   - A `Cookie` of Weave had no public way into an answer of axum. The first item of [the order](#the-issues-in-order) added one (`IntoResponseParts`).
3. **What `App::api` puts around the routes,** and `App::merge` does not:

| Rule | Answer |
|---|---|
| The check of the origin of [ADR 0006](0006-forms-and-origin-check.md), for each method but GET, HEAD and OPTIONS | 403 |
| `App::timeout`, until the handler gives its answer. It includes the time to read the body, because the extractors of axum do that. So a body that is too slow is a 500 here, and not a 408 as for a form. An event stream has no limit after its start | 500 |
| `App::body_limit`, as the `DefaultBodyLimit` of axum: it holds for the extractors that read the whole body, such as `Json`, `Bytes`, `String` and `Form`, and one route can set another. A handler that takes the raw `Body` counts itself | 413 |
| A panic is caught | 500 |
| `cache-control: no-store`, unless the route sets another | |
| An unknown path below `/api/`, and a wrong method on a path of this router. A fallback of the router itself is not used, because Weave sets the one of the app. Without `App::api`, such a path gives the 404 page as today | 404, 405 |

   - Weave writes its own errors as JSON with `status` and `message`, the fields of `ServerFnError`: 403, 404, 405, 413 and its 500. The 413 comes from an extractor as text, so Weave writes it again. Any other error that a handler or an extractor gives stays as it is, for example the 422 of `Json`.
   - **A client that is not a browser** sends no `Origin` and no `Sec-Fetch-Site`, and passes the check, as for a form action. It has no cookie that somebody else could misuse. The route must still check who asks.
   - **GET must not change data,** because it has no check. Weave sends no CORS headers, so a script of another site cannot read an answer.
   - The router is inside `App::middleware`, the security headers and the compression, as `App::merge` is. The base path of [ADR 0010](0010-base-path.md) works as for a page. A static export has no such routes and prints a warning, as for `App::merge`.
4. **Types that both sides share** are `serde` types in a module that both halves compile, as `examples/approvals` does. `App::api` adds nothing to the browser file. A type costs its JSON code: [ADR 0035](0035-wasm-size-and-splitting.md) measured about 2.4 KB (raw) for the reader of a `Vec` of one row type.

### B. One request, several transports

5. **`weave::http::Request` gets a transport outside the browser.** `Backend::…start()` puts it into the driver of the app, and `send` takes it from there. So the functions that call the API need no new argument, and two apps in one test thread do not mix, unless they share one `TestClock`. Without a backend, `send` gives an error as today.
   - A path with one leading `/` goes to the backend. Another URL is an error, except with `Backend::remote`.
   - `start()` returns at once. Requests wait on the thread of the backend, not on the UI thread. A request that starts before the backend is ready waits for it, inside its own time limit.
   - `backend.state()` is a signal: `Starting`, `Ready`, `Gone` (with a reason) or `OtherVersion`. The app decides what the screen shows. Weave has no error screen.
6. **The code is in a new crate, `weave-backend`, behind features of `weave` that are off:** `in-app`, `socket`, `remote`, and `service` for the program of a process. `weave-desktop` does not change and depends on none of it. `weave-async` gets one general slot in its `Driver`, with no dependency.

| Option | Why not, or why |
|---|---|
| In `weave-desktop`, with features | An app of today would be one feature away, but the server program of a process would then need Surface. |
| The backend as an argument of each call | The browser has none, so the calls would not be shared. |
| A protocol of its own for the process | Status codes, errors, event streams and `curl --unix-socket` would all have to be made again. |
| **A slot in the driver, and a crate of its own** | The calls are the same, and an app that does not use it does not see it. |

7. **The runtime is `tokio` with one thread,** named `weave-backend`. It starts with `start()` and not before. The handlers run there, so the window never waits. A handler that computes or blocks uses `tokio::task::spawn_blocking`, or it holds up the other requests.
   - `Response::json` runs on the UI thread, as part of the function of the load. For large answers that is time that a frame does not have: see [the measurements](#measurements).
8. **The end of the app** drops the requests that wait. A handler stops at its next `.await`, as at a cancel. Weave then waits up to one second for its threads and joins them. A `spawn_blocking` that still runs cannot be stopped: Weave prints that work still runs, and leaves it to the end of the process. An app that must not lose a write asks `write.running()` in `close_requested`, as `examples/desktop` does with a flag of its own.
9. **An app that uses none of this stays as it is.** CI checks it for `examples/desktop`, and for a small desktop app of the tests that uses `weave` with `load`, `write` and `Request` and no feature: `cargo tree -e normal` has none of `tokio`, `hyper`, `axum`, `tower`, `reqwest`, `rustls`, `native-tls` and `weave-backend`. The example has none today, and it does not use the crate `weave`, so it alone would not be enough. The thread is made only in `start()`, and a test counts the threads of an app without a backend.

### C. Done, not done, unknown

10. **`weave::http::outcome(&result)` gives `Outcome::Done`, `NotDone` or `Unknown`** for the result that `on_done` gets. The rule is on the safe side: what is not certain is `Unknown`.

| Result | Outcome | Browser | In the app | Socket | Remote |
|---|---|---|---|---|---|
| `Ok`: a status from 200 to 299 | Done | yes | yes | yes | yes |
| `HttpError::Status` 400 to 499: refused | NotDone | yes | yes | yes | yes |
| `HttpError::Status` 300 to 399: a redirect that is not followed | Unknown | never | yes | yes | yes |
| `HttpError::Status` 500 to 599: the handler began, or a proxy lost it | Unknown | yes | yes, also for a panic | yes | yes |
| **`HttpError::Unreachable`, added with the desktop part (item 2):** no connection, or another version. No byte of the request was sent | NotDone | never: a browser does not say | when the backend ended | yes | yes |
| `HttpError::Network`: the connection ended before the answer was complete, or `idle_limit` passed | Unknown | yes | only by `idle_limit`, or a stream that breaks | yes | yes |
| `HttpError::Decode`: the answer is not the expected JSON, or the request could not be written | Unknown, because one variant has both | yes | yes | yes | yes |
| `Failure::TimedOut` | **Unknown** | yes | yes | yes | yes |

   - **So the three outcomes mean the same with each transport.** What differs is how often `Unknown` comes. The browser cannot say `Unreachable`, so it says `Network`: less exact, not wrong.
   - A server that breaks the meaning of 4xx breaks this table. An app with such a server reads the status itself.
11. **`write` at its time limit does what it does today:** it drops the request, the state is `TimedOut`, and it is never sent again ([ADR 0028](0028-loading-and-timers.md), decision 22). The thread of the backend then closes the connection, and hyper drops the handler at its next `.await`. A remote service behind a proxy may not hear of it. In the app the task is stopped in the same way. So a handler can stop **between two steps**, with each transport. Work that must be complete runs in one `spawn_blocking`, or in one transaction.
12. **Weave never sends a request again when a byte of it may have left,** also not after a lost connection. Below `reqwest`, `hyper-util` can move a request that was not sent at all to a new connection: nothing can happen twice then. The retry of `reqwest` itself, for refusals of the protocol, is off. `load` has `retry`, as before.
13. **To find out what happened is the work of the app.** Put a key into the input of the write, which stays the same for each try (`Idempotency-Key`, or a field). The service keeps the key with its result, in the same transaction as the change. Then a second `run` with the same key is safe, or a GET asks for the key. Weave keeps no keys, because only the store of the app can do both at one time.

### D. A backend process

14. **A Unix domain socket in a folder of the user,** with `axum::serve`. The app names the folder: Weave has no default, because the length of the path is limited (103 bytes and a zero on macOS) and only the app knows a place that is not cleaned. A path that is too long is an error that says so. Windows has no such listener in tokio. The desktop part runs on macOS only today.
15. **What Weave does, and what the app does:**

| Moment | Weave | The app |
|---|---|---|
| **Start** | `launch` runs the command when nothing answers: at `start()`, or at the first request with `.on_first_request()`. One time for each `start()` or `connect()` | Names the program and its arguments, and where its log goes |
| **Ready** | The socket file is no proof. Ready is the answer of `GET /_weave/service` with the name, the version and `ready`. It tries each 30 ms for up to 5 seconds (`ready_within`), then the state is `Gone`. The window does not wait | Loads its data in the function that it gives to `serve`: the service answers `starting` until that returns. Shows `Starting` |
| **Crash** | Weave holds one connection open for this. When it ends, Weave connects one more time, and then the state is `Gone`, without a timer. Requests on their way are `Network`, new ones are `Unreachable` | Says so on the screen |
| **Again** | **Nothing by itself.** `backend.connect()` connects, and launches when nothing answers | Decides when, and whether to ask the user |
| **The window closes** | `Life::WithApp`: the child has a pipe as its standard input, and `serve` ends when the pipe does. This also works when the app is killed, or quits without its close hook. `launch` says so in an environment variable, and only then does `serve` watch the pipe: any other service has no pipe, and would end at once. `Life::Own`: the child gets its own process group, and goes on | Chooses one. `WithApp` is for one running app: a second one does not connect to its service, and gets `Gone` with that reason (it compares the process ID of the other side with that of its own child). With `Life::Own`, the app alone decides when it stops, with a route of its own that calls `Stop` |
| **Another version** | Each side has a version and the oldest other side that it takes (`accepts(3)`). **The newer side decides,** because an old one cannot know what came later. No match: the state is `OtherVersion` with both numbers, and no request of the app is sent | Raises the version with each change, and `accepts` when the other side would go wrong. New fields have `#[serde(default)]`. Asks the user, then stops the old service |
| **Two at one time** | `serve` holds a lock on a file in the folder until its process ends. A second one waits for the lock for up to 5 seconds, because the old one can be about to end. Then it ends with its own exit code, and has touched nothing. When a service answers meanwhile, the app connects to that one | Nothing. With `Life::Own`, two apps share one service |
| **An old socket file** | Only the holder of the lock removes it before it binds. At its end it removes the file only when it is still the one that it made (device and inode). The lock file stays | Nothing |

   - The lock is `File::try_lock` of `std`. The system releases it when the process ends, also after a crash (checked with `SIGKILL`), so there is no old lock and no file with a process number.
   - **A process in another language** answers `GET /_weave/service` and takes the lock itself, or does not use `Backend::socket`: see decision 20.
16. **What Weave leaves to the app:** when to stop or replace a service, what the screen shows, a supervisor, the start at login, and an update of the program.
17. **Bytes in quantity do not go through JSON.**
   - A handler can answer with bytes, and `Response::into_bytes` gives them without JSON. They are copied out of the socket one time, so this is not for the app that needs no copy at all. Weave sets the buffers of the socket to 256 KB on both sides (`Service::buffer` changes it), because the 8 KB of macOS are slow for this: see [the measurements](#measurements).
   - For frames or terminal output, the app opens a second socket in the same folder, with a format of its own. `service.path("frames")` gives the path, and `same_user(&stream)` does the check of the user. Weave does nothing else there.
18. **Events use `event_source`,** which then works on the desktop too, with server-sent events ([ADR 0019](0019-server-sent-events.md)).
   - **After a break, events are missing.** Each time the state becomes `Open`, the app loads all again. The state is a signal, so that is one effect.
   - A reader that is slow does not hold up the service: each connection has its own task, and the app uses a channel that drops the oldest, for example `tokio::sync::broadcast`. At `Lagged` it sends an event that says "load all again".
   - On a socket, Weave does not try again by a timer, because nothing should run while the app is idle: the stream opens again with `backend.connect()`. A remote stream tries again, first after one second and at most each 30 seconds.

### E. A remote API, and a server that is not Weave

19. **`Backend::remote(base)` uses `reqwest`** with one connection pool, in the same thread. `base` can have a path, and `/api/notes` is added to it.
   - `header(name, f)` calls `f` for each request, so a new token counts at once. It is set at the start and not in the calls, because the calls are shared with the web, where a cookie does it. Weave refreshes no token.
   - A redirect is followed only on the same origin, and any other one is a `Status`. `reqwest` removes `authorization` and `cookie` on the way to another host, but not a header of the app.
   - `http://` is an error, except for `127.0.0.1` and `[::1]`. The name `localhost` is refused, because it can mean either of the two. A request to these addresses never uses a proxy of the system or of the environment, which `reqwest` would do.
   - Without a network, requests are `Unreachable`, and a load keeps its old value with an error. Weave has no copy for work without a network. An app that wants one has a process with a store, and that process talks to the remote API: the interface does not change.
20. **A server that the app starts on a port of localhost** is a remote with an address that comes late: `Backend::remote_from(|cancel| async { … })`. The function starts the child, reads the address and asks if it is ready. It gives the address and the secret. It runs at the first request. When a connection is refused, a request ends without an answer, or the app says that the child ended (`backend.gone()`), the state is `Gone`, and Weave uses neither of them again, because another program can get the port. A server that only ends a connection that is idle is not gone. `connect()` runs the function again. It runs on the UI thread, as the function of a load, and its `Cancel` is that of the backend. The server can be written in any language: Weave expects no handshake and no error format. Such a port needs a secret: see the next section.
21. **Streams as an answer.**
   - `Request::events(&cancel, f)` sends any method and gives each server-sent event of the answer to `f`. A cancel closes the connection, and the service must stop its work then.
   - `Request::idle_limit(time)` ends a request when no byte came for this time, also no keep-alive comment. With `time_limit(Duration::MAX)` a long answer then has no other limit. It ends as `Network`, so the outcome is `Unknown`.
   - A 429 is `Status` with `retry_after`, as today, and the outcome is `NotDone`: `on_done` can set a timeout and call `run` again.

## Security

| Who | Web, `App::api` | In the app | Socket | A port on localhost | Remote |
|---|---|---|---|---|---|
| Another website in the browser of the user | Can send a POST. The browser adds a `Lax` cookie only when the site is the same, for example a sibling subdomain. **The check of the origin** refuses it. It cannot read an answer: no CORS headers | No way in | No way in: a page cannot open a Unix socket | **Can send requests.** The secret, and a check of `host` and `origin`. The server must do both: Weave has none for a port | The remote service has its own check. The app has a token and no cookie |
| Another user of the computer | As any client | No way in | **The folder has mode 0700** and the socket 0600. Then the user ID of the other side is compared | Can connect. The secret stops it | Not concerned |
| Another program of the same user | As any client | No way in | **Can connect.** Weave does not stop it: such a program can read the files of the user too | Can connect. The secret is a small hurdle | Can read what the user can read |
| Somebody on the network | TLS of the proxy, and the login | No way in | No way in | No way in while it listens on `127.0.0.1` only | TLS |

- **The login cookie** has `HttpOnly`, `Secure`, `SameSite=Lax` and the prefix `__Host-` ([ADR 0020](0020-sessions-and-signed-cookies.md)). `Lax` alone is not enough: it lets a form of a sibling subdomain through, and a link from anywhere sends the cookie with its GET. So the check of the origin is on, and GET changes nothing.
- **The folder of the socket.** Weave makes it with mode 0700. It refuses a folder that is a link, belongs to another user or is open to others. The mode of the folder counts from the start, and that of the file only after `bind`: a new socket file had mode 755 in our test. That is why both are needed.
- **Both sides compare the user** with `getpeereid`, which `UnixStream::peer_cred` of tokio calls: the service before it reads, and the app before it sends. So a service of somebody else gets no request.
- **A port on localhost** is only for a server that cannot use a socket. The app makes a random secret for each start, gives it to the child through its environment or standard input and not as an argument, which other users can see, and sends it as a header. After the child ended, another user can listen on the same port, so an address and a secret are never used again (decision 20).
- **The token of a remote API** belongs in the Keychain. It does not belong in a settings file, a URL or a log. Weave asks the function for it, keeps no copy, and hides the value in `Debug`. TLS uses the certificates of the system, and there is no switch to turn the check off.

## Measurements

Measured on 2026-12-26 on an Apple M1 Max with macOS 27.2, Rust 1.99.1, axum 0.8.9, hyper 1.13 and tokio 1.54.1, release build. The programs were thrown away; they are in a comment of the pull request.

**The machine was not quiet:** the load average was 20 to 35 on 10 cores, from other builds. So read the medians, which two runs agree on, and take the slowest 1% as what a busy computer does, not as a property of the transport.

### One call

The time from the call to a typed value in the caller. Each value is a list of rows with five fields. "On a thread" goes to another thread and back, as an app does it. The socket goes to another process, on a connection that is open. 20,000, 10,000 and 300 calls for each run, in five rounds that alternate. A range is the two runs. The slowest 1% has only 3 samples in the last column, so it says little there.

| Way | 1 row, 87 bytes: median | slowest 1% | 100 rows, 9 KB: median | slowest 1% | 9,000 rows, 830 KB: median | slowest 1% |
|---|---|---|---|---|---|---|
| A plain call | 0.08 µs | 0.2–0.3 µs | 3.4–3.5 µs | 3.7–3.8 µs | 0.35–0.36 ms | 1.6–4.0 ms |
| A plain call and JSON, no router | 0.33 µs | 1.0–1.2 µs | 27 µs | 35–65 µs | 2.5–2.6 ms | 7.5–11 ms |
| The `Router` in memory, same thread | 1.0–1.1 µs | 1.3–3.5 µs | 29 µs | 35–84 µs | 2.6 ms | 4.9–7.6 ms |
| A plain call on a thread | 5.1–5.2 µs | 0.03–1.3 ms | 8.5–8.7 µs | 44–63 µs | 0.37 ms | 1.1–7.5 ms |
| **The `Router` in memory on a thread** | **6.5–8.8 µs** | 0.02–2.0 ms | **36 µs** | 0.14–0.20 ms | **2.7 ms** | 4.7–27 ms |
| **Unix socket, 256 KB buffers** | **26–27 µs** | 0.41–0.48 ms | **57–58 µs** | 0.48–0.82 ms | **2.9–3.0 ms** | 4.8–47 ms |
| Unix socket, 8 KB buffers of macOS | 26–31 µs | 0.07–12 ms | 64–71 µs | 0.46–1.2 ms | 4.0–4.4 ms | 37–149 ms |

- **The router itself costs 1 to 2 µs for small answers, and under 0.1 ms for the largest. The cost is JSON:** about 0.24 µs for each row here, both ways.
- The medians are all below one frame (8 to 17 ms). For 9,000 rows, JSON takes 2 ms, a part of it on the UI thread, and the slowest 1% is longer than a frame in several rows.
- So the numbers do not speak against `Backend::in_app` for small data, and they do for large data.

### Bytes that are no JSON, 900 KB, over the socket

| Buffers on both sides | HTTP: median | slowest 1% | No HTTP: median | slowest 1% |
|---|---|---|---|---|
| 8 KB, macOS | 0.95–0.99 ms | 2.3–2.8 ms | 0.77–0.86 ms | 1.7–2.4 ms |
| 64 KB | 0.18–0.21 ms | 0.5–0.8 ms | 0.14–0.18 ms | 0.3–1.0 ms |
| 256 KB | 0.10–0.11 ms | 0.3–0.4 ms | 0.05 ms | 0.2 ms |
| 2 MB | 0.10–0.11 ms | 0.3 ms | 0.05–0.06 ms | 0.2 ms |

- **The buffer matters more than HTTP:** 256 KB make it about nine times faster. HTTP costs about 0.05 ms.
- In this test, 256 KB and 2 MB are alike. For small calls, the slowest 1% was lower with 2 MB in both runs (0.17–0.20 ms for 1 row, 0.15–0.23 ms for 100 rows), with the same medians. That is less than what the machine itself adds, so we draw no conclusion. An app in real use reports that its slowest 1% got many times better with 2 MB in place of 8 KB. A picture then fits into the buffer in one piece. So 256 KB is the start value, and an app with large messages sets more than its largest one.

### The size of the program

`examples/desktop` with a release build and the default profile of Cargo, on Apple silicon. Each part does one real call, so that the linker keeps it. The columns are the growth against today; without symbols is after `strip`. Crates counts the packages in `cargo tree -e normal`, today 146.

| Added to the app | File | Without symbols | Crates |
|---|---|---|---|
| Today | 61.2 MB | 58.7 MB | 146 |
| `tokio`, one thread | +0.17 MB | +0.12 MB (0.2%) | 147 |
| **In the app:** `tokio` and a `Router` with JSON | +0.58 MB | +0.43 MB (0.7%) | 165 |
| **Socket, the side of the app:** `tokio` and the client of `hyper` | +0.69 MB | +0.52 MB (0.9%) | 160 |
| Both | +1.04 MB | +0.77 MB (1.3%) | 173 |
| `reqwest` without TLS, with `tokio` | +1.77 MB | +1.33 MB (2.3%) | |
| **Remote:** `reqwest` with `native-tls` | +2.02 MB | +1.49 MB (2.5%) | |
| **Remote:** `reqwest` with `rustls` and `ring` | +3.60 MB | +2.77 MB (4.7%) | |
| **Remote:** `reqwest` with `rustls` and `aws-lc-rs`, its default | +5.13 MB | +4.21 MB (7.2%) | |
| Both, and `reqwest` with `aws-lc-rs` | +5.51 MB | +4.48 MB (7.6%) | 219 |

- The example is large already, so the shares are small. An app that is small feels the megabytes more.
- TLS alone costs 0.2 MB with `native-tls`, 1.4 MB with `ring` and 2.9 MB with `aws-lc-rs`, without symbols.
- **Threads:** one for the runtime. `reqwest` looks up a host name on one more, which `tokio` ends after 10 idle seconds. To start the runtime on its thread took 22 and 95 µs (medians of two runs of 200).

### What we checked at the edges

| Question | Answer |
|---|---|
| Connect without a file; with the file of a process that was killed | `NotFound`; `ConnectionRefused`. Both say that nothing was sent |
| `bind` on an old file | `AddrInUse`. The file stays after `SIGKILL`, and the lock is free |
| A client leaves after 100 ms, the handler needs 300 ms | It does not finish, over the socket and in memory |
| A handler panics | Over the socket the connection ends without an answer, in memory the task fails. So Weave catches it, and both give 500 |
| Unknown path, wrong method, JSON over the limit | 404, 405 and 413, over the socket and in memory |
| The service ends between two requests of one connection | Once the client saw the end, hyper gives the request back unsent: `Unreachable`. When the bytes were already on their way, it is `Network` |
| The app is killed (`SIGKILL`) | The child saw the end of its pipe after 3 ms |
| Setting the buffer of a connection that the client closed already | `EINVAL` on macOS. The service must ignore it: our first test program ended there |

Not checked: a second user of the computer, because that needs another account. The mode was tested with the same user: mode 000 gives `PermissionDenied`.

## Tests of an app

- **`weave::testing::FakeBackend`** takes the place of a transport, without a thread or a socket, and works with `TestClock` and `Harness`. `next()` gives the oldest request: its method, path, headers and body. The test then calls `answer(response)`, `answer_after(time, response)`, `refuse()` (gone before the request: `Unreachable`) or `drop_connection()` (gone after it: `Network`). It holds an answer as long as it wants, sends events and ends their stream. The names follow `Calls`.
- **`FakeBackend::listen(service)`** does the same on a real socket, for the start, the version and the lock.
- A test with the real routes uses `Backend::in_app(routes(…))` in a `Harness`, and `Harness::wait`.

## When the backend gets too large

This text goes near the start of the README, of the guide and of `weave llm`, together with the first item of [the order](#the-issues-in-order), which is the first part that is built. Not before: they describe what exists.

> **The built-in backend is for small apps.** For a large or complex product, use a backend of its own, and let Weave call it. The pages and islands are still meant for large consoles.

Move when one of these is true:

- Other teams or other clients depend on the API.
- It must be deployed, scaled or restarted apart from the pages.
- Work must survive a restart, run at a time, or go on after the answer. Weave has no queue and no schedule.
- The rules of the business are more code than the pages.
- It needs what is left out below, for example rate limits or OpenAPI.

How to move:

- **Web:** start the same `Router` in a program of its own, with `axum::serve`. Let the proxy send `/api/` there. The islands do not change. The checks of `App::api` do not move along: the new program checks the origin and the login itself.
- **Desktop:** change the line of the start. The calls and the screens do not change. **This does not hold for two things:** a screen that relied on an answer in microseconds now needs a state for "loading", and a write now meets `Unknown` more often.

## Left out

A database or an ORM, accounts, a queue, scheduled work, work after the answer, OpenAPI, rate limits and WebSocket. Also: Windows, a copy of remote data for work without a network, uploads as `multipart` outside the browser, and a switch between a local and a remote backend while the app runs. Nobody asked for the last one.

## The issues, in order

**Now only 1 is made.** It is a release of its own, and it goes out alone. Items 2 to 7 are accepted as designed, but nothing waits for them, so each one is built when an app needs it (decision 1 of the maintainer). The numbers show the order of the dependencies, not a plan: 2 is the base of 3 to 7, and no order of the desktop cases is advised.

1. **`App::api`.** No desktop part.
   - [ ] A route reads the session, `App::state` and a JSON body, and answers JSON and a cookie, with and without a base path.
   - [ ] A POST, PUT, PATCH and DELETE from another origin with the session cookie give 403, and the handler does not run. A client without `Origin` and `Sec-Fetch-Site` passes.
   - [ ] An unknown path, a wrong method, a body over the limit, a slow handler and a panic give the status of decision 3, and the errors of Weave are JSON. An event stream is longer than `App::timeout`.
   - [ ] `App::merge` and `examples/approvals` before its change work as before. An app without `App::api` has the same browser file, byte for byte.
   - [ ] `examples/approvals` uses it. The text above is in the README, the guide and `weave llm`.
2. **The transport, the outcomes and `FakeBackend`.** No async runtime.
   - [ ] One function with a `Request` runs in Chromium and, with `FakeBackend`, in a `Harness`.
   - [ ] A test for each row of decision 10. A write is sent one time in each.
   - [ ] CI checks the dependencies of decision 9. The release build of both apps of that check grows by less than 0.1%.
3. **The socket: `Backend::socket` and `serve`,** for a service that runs already.
   - [ ] Tests with two processes: ready, a wrong version, two services at one time, an old file, a crash with a request on its way, a folder that is open to others, a path that is too long.
   - [ ] An old service takes 2 seconds to end: the new one waits for the lock and then serves, with one `launch`. No service removes a socket file that it did not make while another one holds the lock.
   - [ ] A second process never calls the function that opens the store.
   - [ ] The first view comes while the service does not answer. An idle app has no wake in 10 seconds.
4. **`launch`, and the two lives.**
   - [ ] `Life::WithApp`: the child ends after `SIGKILL` of the app, and a second app does not connect to it. A service that somebody starts by hand, with no standard input, does not end. `Life::Own`: it goes on, and a second start of the app connects to it.
   - [ ] After a crash nothing starts by itself. `connect()` starts it one time.
5. **Events outside the browser:** `event_source`, `Request::events` and `idle_limit`.
   - [ ] After a break and `connect()`, the state is `Open` again and the app loads all. A reader that stops does not hold up another one.
   - [ ] A keep-alive holds a silent stream open, and silence ends it at the limit.
6. **`Backend::remote` and `remote_from`.**
   - [ ] Against a test server with TLS: a good certificate, a wrong one, a redirect to another host that is not followed, a proxy in the environment that a request to `127.0.0.1` does not use, no network.
   - [ ] The token is in no `Debug` text and no error text. A child server in another language works with `remote_from`.
7. **`Backend::in_app`,** when an app asks for it (see [the decisions of the maintainer](#decisions-of-the-maintainer)).
   - [ ] The routes of an example run on the web and in a `Harness`. The end of the app leaves no thread, unless a `spawn_blocking` still runs.

## Consequences

- An app writes its calls and routes one time. The start decides where they run.
- With item 2, `HttpError` gets a variant, so a `match` without `_` does not compile until the app adds it. Item 1 does not change `HttpError`.
- Weave has a second place with rules for a request, `App::api` beside `App::merge`. The table above says which one to use.
- `docs/architecture.md`, and the README sections "Desktop" and "Not in the MVP", change with the issue that builds each part.
- [ADR 0028](0028-loading-and-timers.md) says that Weave does not include the backend, and brings no HTTP client for the desktop. This ADR changes both as its parts are built.

## Decisions of the maintainer

The maintainer answered these four questions on 2026-12-26, also on [issue 245](https://github.com/chrischeng-c4/weave/issues/245).

1. **Only the web is built now: `App::api`, the first item of [the order](#the-issues-in-order).** The desktop items 2 to 7 are accepted as designed, and each one is built when an app needs it. None of the three desktop apps that we asked is waiting for one. Not chosen for now: the socket first, as recommended, and `Backend::in_app` first, as the smallest one.
2. **A new variant `HttpError::Unreachable` is added,** with the desktop part (item 2), before 1.0. Without it, "the service is not running" and "the connection broke in the middle" look the same, and an app must treat both as `Unknown`. Not chosen: only a text inside `Network`, which no app can test.
3. **TLS for `Backend::remote` is `rustls` with `ring`, and the certificates of the system.** It costs 2.8 MB without symbols, 1.4 MB less than the default of `reqwest`. Not chosen: `native-tls`, because on macOS it uses Secure Transport, which Apple has deprecated; `aws-lc-rs`, the largest.
4. **Routes are only an axum `Router` that `App::api` takes, with no file scan.** It is the one value that works in each case: the web, the desktop, and a process. Not chosen: files below `src/routes/api/`, and a second way to write routes for the desktop.
