# ADR 0038: the rest of a body that is too large

Status: accepted (2026-12-27)

## Context

A request body over `App::body_limit` gets 413 ([ADR 0006](0006-forms-and-origin-check.md), [ADR 0016](0016-file-uploads.md), [ADR 0037](0037-small-backend.md)). Weave answered at once and did not read the rest.

hyper 1.13 then does this for HTTP/1.1. When the body is dropped before its end, hyper reads once what is there (`poll_drain_or_close_read`). If the body still goes on, it closes its read side, disables keep-alive, writes the answer and closes the connection. The connection closes with unread data, so the system resets it. A browser that still sends can lose the answer. Firefox does: for a body of 2 MB with a limit of 100,000 bytes, it shows a network error and no 413 ([issue 235](https://github.com/chrischeng-c4/weave/issues/235)). Chromium shows the 413.

hyper has no setting for this. It reads a body only while the service holds it and asks for it.

## Decisions

1. **Weave reads the rest and throws it away, then it answers,** unless the rest is declared too large to be read (decision 6). Piece by piece: no piece is kept. The client has sent everything when the answer goes out, so the answer does not depend on how a client treats an early answer. When the body ends here, the connection stays open for the next request.
2. **This is in the request code of Weave,** not in an accept loop or a setting of hyper. It works with `weave::serve` and with `App::into_router` below another server.
3. **Two bounds.**
   - **Bytes:** after the refusal, Weave reads at most `20 × App::body_limit + 64 KiB` more. These are the bytes of the body, not those on the wire. The 64 KiB is for the boundaries and the other fields of a form beside a file of 20 times the limit. There is no setting.
   - **Time:** the deadline of the request, `App::timeout` from its start. It is the time that a client already has to send a body below the limit. At the deadline, Weave stops and answers 413. An app that sets no time limit (`timeout(None)`) has no time bound at all, as for a body below the limit: a client that stops sending holds the request.
4. **After a bound, the answer has `connection: close`** (HTTP/1.x). hyper closes the connection. A browser that still sends can show a network error, as before.
5. **Which answers.**
   - The 413 of a form action and of a server function for the size of the body.
   - Each 413 of a route of `App::api`, from an extractor or from the handler, while the body is not read to its end. The extractors drop the body, so the layer of `App::api` gets it back when the handler lets go of it. The bytes come from `App::body_limit`, not from a `DefaultBodyLimit` of a route.
   - Not the other refusals. A request from another site (403), with another `content-type` (415) or too slow (408) is not read further. The other 413 of a form (a file, the parts, the fields) come after the whole body.
6. **The declared length decides before a byte is read.**
   - A form action and a server function refuse a declared length over the limit before they read the body.
   - **A rest that is declared over the byte bound of decision 3 is not read at all.** The 413 goes out at once, with `connection: close`. Such a rest is never read to its end, so the connection closes in any case, and Firefox shows its network error in any case. Chromium shows a 413 that arrives while it still sends. Reading first would only delay it: with the defaults, by about 20 MiB of upload.
   - The rest is what the declared length has left (the lower bound of `size_hint`). So this holds for all three kinds of route, also when an extractor or a handler of `App::api` read a part.
   - A body without a declared length (chunked) is read to the bounds.
7. **`Expect: 100-continue`.** A client that asks first has not sent the body. When nothing of the body was read, Weave reads nothing of it, so no `100 Continue` goes out and the client gets the 413. With decision 6, this is so for each form action and server function with a declared length over the limit. When something was read, `100 Continue` is out already, and Weave reads the rest as for any request. As hyper does, Weave ignores `expect` of HTTP/1.0. A client that asks first and then sends without waiting for the answer can get the network error. An extractor of `App::api` reads before it knows the length is too large, as before.

## The worst case for one request

For a request that nobody signed in for, with `L` as `App::body_limit`. Each bound can be passed by one piece of hyper.

| | At most | With the defaults (`L` = 1 MiB, 30 s) |
|---|---|---|
| Bytes of the body, declared length up to `20 × L + 64 KiB`: form action and server function | the declared length | about 20 MiB |
| Bytes of the body, declared length over that: form action and server function | 0 | 0 |
| Bytes of the body, without a declared length | `L + 20 × L + 64 KiB` | about 21 MiB |
| A route of `App::api` with a `DefaultBodyLimit` of `R`, declared length or not | `R + 20 × L + 64 KiB` | |
| Time | `App::timeout` | 30 s |
| Memory, while the rest is read | one piece of hyper, about 500 KiB | the same |

- **The bytes on the wire and the CPU time are bounded by the time, not by these numbers.** hyper does not count the framing of a chunked body as body. A client that sends chunks of 1 byte sends 6 bytes for each byte, and one that pads the size line of a chunk can send much more. The same is so for a body below the limit. A proxy can limit it.
- A client could already hold a request for `App::timeout`, with a body below the limit that it sends slowly. So the time is not new.
- What is new: a request over the limit and within the bound no longer ends at once, and neither does one without a declared length. It can bring up to 20 times more incoming traffic than before. A connection whose rest was read to its end takes the next request. Weave does not limit the requests at a time ([ADR 0016](0016-file-uploads.md)); limit them, and the rate, in a proxy.
- The bound grows with `L`. An app with a limit of 20 MiB reads up to about 420 MiB of a refused body, if it arrives within `App::timeout`.
- The bound does not follow a route limit. A route with a limit of 200 MiB in an app with `L` = 1 MiB reads a declared body of 219 MiB to its end before the 413, and answers one of 230 MiB without reading the rest.

## Measurements

On 2026-12-27, on one Mac, over loopback.

| What | Before | After |
|---|---|---|
| Firefox, 2 MB with a limit of 100,000 bytes | network error | 413, with and without JavaScript |
| Chromium, the same | 413 | 413 |
| Read by the server of a body of 2 MB, limit 100,000 bytes (in memory) | 100,352 bytes | all of it |

With the default limit of 1 MiB, a client sent a body of 20 times the limit plus 500 bytes and read the answer, five times for each route, in a release build: 12 to 53 ms. The largest piece that hyper gave a handler was 507,904 bytes. A native test holds that at most two pieces are in memory while the rest is read. The memory of the whole process was not measured.

## Alternatives

- **Answer first, read in a task of its own.** The client learns sooner. But the task outlives its request, and whether a browser reads an answer while it sends is its own matter. That is the failure of issue 235.
- **A fixed number of bytes, for example 16 MiB.** It does not scale: an app with a larger limit would not get its 413 for a file a little over the limit.
- **No bound on the bytes, only the deadline.** A fast client could send gigabytes in 30 seconds.
- **A setting.** Nobody has asked for one, and the bound follows `App::body_limit`.

## Consequences

- When a client gets its 413, by the size of the body of a form post with the defaults:

  | Declared length | Answer | Chromium | Firefox |
  |---|---|---|---|
  | up to 1 MiB | accepted | | |
  | over 1 MiB, up to 21,037,056 bytes | after the client has sent the body, or at `App::timeout` | 413 | 413 |
  | over 21,037,056 bytes | at once, `connection: close` | 413 | network error |
  | none (chunked) | at the end of the body, at the bound or at `App::timeout` | | |

  The browser columns are for a body that arrives within `App::timeout`. At the timeout the browser still sends, so it can show a network error. With the default limit, a body near the bound needs about 6 Mbit/s for that. The row over the bound is inferred from the behavior before this decision: it was not measured, and no browser test sends such a body.
- Put a check of the size in the page when users pick files over the bound.
- Not covered: the routes of `App::merge`, a 413 that a layer of `App::middleware` gives, a handler of `App::api` that moves the body into a task of its own, and a 413 of a proxy in front of the server.
- HTTP/2 was not tried. It resets one stream and not the connection.
