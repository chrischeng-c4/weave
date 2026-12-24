# ADR 0030: files over HTTP in islands

Status: accepted (2026-12-24, [issue 171](https://github.com/chrischeng-c4/weave/issues/171), epic [168](https://github.com/chrischeng-c4/weave/issues/168)). All decisions are built: 1 to 10 with issue 171, and 11 to 17, the [progress of an upload](#progress-of-an-upload), with [issue 194](https://github.com/chrischeng-c4/weave/issues/194).

## Context

`weave::http::Request` ([ADR 0028](0028-loading-and-timers.md), decision 53) sends GET, POST, PATCH and DELETE with a JSON body, and gives the text of the answer. An island that gets a report as a PDF, sends a photo, or talks to an API with PUT must write its own `fetch` with an `AbortController`, the base path and the reading of an error. That is what decision 53 removed for JSON.

This ADR adds the answer as bytes with its headers, PUT, `multipart/form-data`, and the progress of an upload. The rules of ADR 0028 stay: one request, never sent twice, no login of its own, and a cancel aborts it.

## What an app writes

```rust
use weave::http::{File, HttpError, Multipart, Request};

async fn report(month: String, cancel: Cancel) -> Result<Report, HttpError> {
    let answer = Request::get(format!("/api/reports/{month}")).send(&cancel).await?;
    let name = answer.header("content-disposition").map(str::to_owned);
    Ok(Report { name, bytes: answer.into_bytes() })
}

async fn send_photo(photo: File, cancel: Cancel) -> Result<Saved, HttpError> {
    let form = Multipart::new().text("album", "tea").file("photo", photo);
    Request::post("/api/photos").multipart(form).send(&cancel).await?.json()
}
```

With a progress, only the name of the last step changes, and the write has one more signal:

```rust
async fn send_film(film: File, cancel: Cancel) -> Result<Saved, HttpError> {
    let form = Multipart::new().file("film", film);
    Request::post("/api/films").multipart(form).send_with_progress(&cancel).await?.json()
}

let upload = write(send_film).time_limit(Duration::MAX);
// {move || upload.progress().get().map(|now| format!("{} of {} bytes", now.sent, now.total))}
```

## Decisions

### The answer

1. **A `Response` keeps the bytes of the body.** `bytes()` borrows them, and `into_bytes()` gives them away without a copy. There is no other `send` for a binary answer: the app asks for what it needs after the answer came, as with `text` and `json`.
   - `text()` still gives `&str`, with the same result as before: UTF-8, without a byte order mark at the start, and U+FFFD for bytes that are not UTF-8. It is made only when the app asks. The bytes of a PDF are never turned into text.
   - The whole body is in memory, one time in the browser until it is copied, and one time in the memory of the island. A clone of a `Response` copies it. For a large file that needs no header of the app, a link with `download` is better: the browser then writes it to the disk itself.
2. **`header(name)` gives any header that the browser shows,** and not only `content-type` and `content-disposition`. The case of the name does not matter.
   - One function for all names is smaller than one for each, and an app also needs others, such as `etag` or a count of pages.
   - The browser joins the values of a header that came more than once with `, `. It never shows `set-cookie`.
   - From another origin it shows only a few headers. `content-type` is one of them. `content-disposition` is not: the server must list it in `Access-Control-Expose-Headers`.
   - Weave does not read the file name out of `content-disposition`, and it does not save a file. See "Left out".
3. **A test can make a `Response`:** `Response::new(status, body)` and `with_header(name, value)`. A load whose function gives a `Response` can then be answered with `testing::Calls`, as an `HttpError` can already. A function of the app that reads a `Response` can be tested too. `new` panics for a status outside 200 to 299, because `send` never gives one.
4. **An error keeps its body as text.** `HttpError` does not change. The body of an error is a message, and a change of the type of `Status` would break apps.
5. **A cancel also stops the body.** The signal of the `Cancel` belongs to the whole `fetch`, so it stops an upload that is on its way, and an answer whose headers came already.

### The request

6. **`Request::put(url)`** is as `patch`.
7. **`Request::multipart(form)`** sends `multipart/form-data`. `json` and `multipart` both set the body, and the last call counts.
   - `Multipart::new()`, `.text(name, value)` and `.file(name, file)`. The parts keep their order, and a name can come more than once. The browser sends the end of a line in a text as CRLF, as for each form.
   - Only an app that calls `multipart` has the code for it in its `.wasm` file: `multipart` makes the `FormData`, and `send` does not know the parts.
   - A browser sends no body with a GET: `send` then gives `HttpError::Network`, as with `json`.
   - The browser makes the body from a `FormData`. Weave writes no multipart text itself: the browser already does it, and it can read a file from the disk while it sends.
8. **With a multipart body, a header `content-type` of the app is not sent.** Only the browser knows the boundary, and the server cannot read the body without it. With `json`, the header of the app still wins. An error would be the other choice, but a helper of the app that sets the headers of all its requests would then break the upload.
9. **`http::File` is a file on both targets.** `File::new(file_name, content_type, bytes)` makes one from bytes. In the browser, `File::from(web_sys::File)` takes one that the user chose, and its bytes never enter the memory of the island.
   - `file_name()`, `content_type()` and `size()` read it. The first two have the names of `UploadedFile` ([ADR 0016](0016-file-uploads.md)). `content_type()` is an empty text when there is none. An app names the file in a message of `on_done`, and refuses a file that is too large before it sends it. There is no `bytes()`: in the browser, that needs a wait.
   - It is `Clone + PartialEq`, so it can be the input of a `write`, and a native test can send one with `Calls`. A clone shares the bytes: a `write` clones its input two times. Two files that the user chose are equal only when they are the same object of the browser, so the same file chosen again is another one. Without this type, the input would be a `web_sys::File`, which a native build does not have.
   - `Debug` shows the name, the type and the size, and not the content.
   - The browser writes the content type in lower case. When it is empty, or has a character that is not visible ASCII or a space, the part has `application/octet-stream`. Any other text is sent, also when it is no content type. In the name of a file it writes `"`, a carriage return and a line feed as `%22`, `%0D` and `%0A`. In the name of a field, each end of a line is `%0D%0A`.
10. **Outside the browser, `send` is an error as before.** The parts can be made there, and `Calls` answers in place of the function.

| Option for the body | Why not, or why |
|---|---|
| A `web_sys::FormData` from the app | No code in Weave. But then the function of the app does not compile in a native test, and each app copies bytes into a `Blob` by hand. |
| Weave writes the multipart text into a `Vec<u8>` | The same code on both targets. But a photo from the user must first be read into the memory of the island, and the escape of names is one more thing to get wrong. |
| **A list of parts, made into a `FormData` by `send`** | The app has one type on both targets, and the browser does the format. |

| Option for the answer | Why not, or why |
|---|---|
| `send_bytes`, or a type for a binary answer | The app must know the kind of the answer before it comes. Two types have the same status and headers. |
| `text()` gives a `Result` or a `Cow` | It breaks each app that calls it. |
| **One `Response` with bytes** | Nothing breaks, and text is made when it is asked for. |

## Progress of an upload

ADR 0028 left this out, and epic 168 asks for it.

**`fetch` cannot do it.** It says nothing about the bytes that were sent. A body from a `ReadableStream` counts only what the browser took from the stream, needs HTTP/2, and does not exist in all browsers. Only `XMLHttpRequest` has the event `progress` for an upload.

11. **`Request::send_with_progress(&cancel)`** uses `XMLHttpRequest`, and `send` stays with `fetch`. So an app that shows no progress has none of this code in its `.wasm` file. One `send` that chooses would put both ways into each app.
12. **The state goes through the `Cancel` and not through a function of the app.** A write goes on after the end of its scope (decision 26 of ADR 0028). A function that writes a signal of that scope would then panic. The write knows whether its scope is there.
    - `Cancel::report_progress(Progress { sent, total })` reports the bytes that were sent and the total. `Progress` is a struct with these two `u64`, so a caller cannot change their order by mistake.
    - It does nothing after the end of the scope, after the answer, after a cancel or a time limit, and in a `load`, which has no progress. So the function of an app never has to ask.
    - It is public. A function with its own request can report too, and a native test calls it on the `cancel` of a call of `Calls`.
13. **The rules of `send` hold there too:** the base path, the last value of a header, the redirect, `HttpError` with `Retry-After`, the bytes and headers of the answer, a GET with a body as an error, one request that is never sent twice, and the abort by `Cancel`. Both ways use one function for the headers of the request and one for the answer. Each browser test of a rule of `send` runs for both.
14. **A `write` has a fourth signal, `progress()`,** with `Option<Progress>`. **`write_each` has `progress(&key)`** for each key, tracked as `running(&key)` is.
    - It is `None` until the first report and when nothing runs: the end of the run clears it, in the same batch as `running`. So the one rule holds for both kinds, and a bar of an upload that is over does not stay. `write_each` could not keep it: there is no rule for when the entry of a key goes.
    - The keys of a `write_each` share one signal for the progress, and it is not the one of `running`. So a report does not run the readers of `running`.
    - A report that is equal to the last one writes nothing.
    - A report in the function itself, before it gives its future, counts from the start of the run.
15. **What the numbers mean.** `sent` is what the browser gave to the network, not what the server read. So `sent` can be the total while the server still works: show that as another state, for example "The server checks the file". `total` is the whole body. For a form this is a little more than the file, because of the names and the boundaries. A browser reports some values on the way, about each 50 milliseconds, and the total at the end of the upload. A request without a body, or with an empty one, reports nothing.
16. **To another origin the browser always asks first.** The listener for the progress makes each request need a CORS preflight, also a plain POST of a form that `send` sends at once. So the server must answer an `OPTIONS` request with a status from 200 to 299 and `Access-Control-Allow-Origin`, and with `Access-Control-Allow-Methods` and `Access-Control-Allow-Headers` for what the app uses. The answer to the request itself needs `Access-Control-Allow-Origin` too, as with `send`. When the first answer is not so, the request is `HttpError::Network`, and no upload starts. In the same origin there is no preflight.
17. **An error without an answer has no reason.** `XMLHttpRequest` does not say why, so `HttpError::Network` has a fixed text. The console of the browser has the reason.

| Option for the end of a run | Why not, or why |
|---|---|
| `progress()` stays until the next run, as `value` and `error` do | It says how far a failed upload got. But each view must then also read `running`, and `write_each` cannot do the same. |
| **`progress()` belongs to the run that is on its way** | One rule. The app takes the size from the input in `on_done`. |

What it costs:

| Part | Cost |
|---|---|
| `XMLHttpRequest` | A second way to send, only for the browser: a listener and its life time, the headers of the answer as one text that must be split, and the abort without an `AbortSignal`. |
| Differences from `fetch` | A second value of a header is added and does not replace the first, a body with a GET is left out without an error, and an answer that has no place in memory is empty. Weave handles the three itself. For the rest see decisions 16 and 17. |
| `weave-async` | A signal in `write` and in `write_each`, and a function of `Cancel`. |
| Size of the `.wasm` file | See "Consequences". Only an app that calls `send_with_progress` pays for the second way. |

## Left out

- **Saving the bytes as a file,** and the file name out of `content-disposition`. The app makes a `Blob` and a link with `download`. A name from a server has several forms (RFC 6266), and an app mostly knows the name.
- **A stream** as the body or as the answer, and the progress of a download.
- **A speed or a time that is left.** The app can count it from the values of `progress()`.
- **A body of plain bytes,** for example a PUT to a store of files. It can come later as one more function beside `json` and `multipart`.
- **Reading the file of an `<input>` for the app.** The app takes it from `Event::raw()`.

## Consequences

- A JSON answer is now copied as bytes and checked as UTF-8 in Rust. Before, the browser gave a string.
- `Debug` of a `Response` shows the text, or only the size when the body is not UTF-8.
- An upload can take longer than the 60 seconds of a write. Set `time_limit`, and `App::timeout` and `App::body_limit` when the route belongs to `App`.
- A call of a `#[server]` function still reads text and gets none of this code.
- **A file can change on the disk after the user chose it.** Chrome looks at the file when something asks for its `size()`. A change after that ends the request, which is `HttpError::Network`. Without that call, Chrome sends the new content. This was checked by hand in Chrome, not in Firefox or Safari, and has no test.
- A file from bytes is one time in the memory of the island, and one time in the browser after `multipart`.
- An app that uses `Request` with JSON only also gets the code for the bytes and the headers of the answer. `examples/approvals` in a release build without `wasm-opt` grew from 805,148 to 819,278 bytes, and with gzip from 205,157 to 208,953.
- The progress of an upload, measured in the same way with `examples/approvals`, which has a `write` and a `write_each`:

  | Build | Raw | gzip |
  |---|---|---|
  | Before decisions 11 to 17 | 819,278 | 208,953 |
  | With them, and no call of `send_with_progress` | 830,045 | 211,954 |
  | One request with `send_with_progress` in place of `send` | 855,610 | 219,390 |

  An app without that call has no `XMLHttpRequest` in its package. The difference between the first two rows is mostly the state of the progress in `write` and `write_each`, which each app with a write has.
- Without a test: what the browser hides from another origin.
