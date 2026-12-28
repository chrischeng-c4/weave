# ADR 0036: a static file is compressed one time

Status: accepted (2026-12-25, [issue 229](https://github.com/chrischeng-c4/weave/issues/229), epic [168](https://github.com/chrischeng-c4/weave/issues/168))

## Context

One `CompressionLayer` of `tower-http` wraps the whole router. So the server compressed the browser package, the files of `public/` and the files of Surface again for each request, on the threads that answer the pages. The WebAssembly file of `surface-showcase` cost about 6 ms of CPU for each request with Brotli and 13 ms with gzip, and 0.08 ms without compression. The numbers are in [issue 229](https://github.com/chrischeng-c4/weave/issues/229); [static cost](../operations/static-cost.md) says how to repeat them.

## Decisions

1. **The compressed bytes are made at the first request for them and stay in memory.** Each router has its own cache.
2. **Brotli has level 6 for these files, and gzip keeps its level 6.** The work is done one time, so it can cost more. Level 9 was measured in the server and not taken: with level 9, the peak memory of one request for a file was about 35 to 41 MB, and with level 6 it is about 7 to 10 MB, for a WebAssembly file that is 0.7% smaller and a stylesheet that is 5% smaller. Pages and all other responses keep the levels of `tower-http` (Brotli 4, gzip 6).
3. **What is kept:** a `GET` answer with status 200 that has `accept-encoding`, and that is either
   - a file that Weave read: the browser package or a file of `public/`, also under a hashed name, with a body that is still the bytes of the file, or
   - an answer below `/_surface/` with `cache-control: public, max-age=31536000, immutable`: the files of `weave_surface::assets_router`.

   An answer with `set-cookie`, `private`, `no-store`, `vary: cookie` or `vary: *` is never kept. Pages, streamed pages, event streams and the other routes of `App::merge` are not looked at.
4. **The key is the SHA-256 of the plain bytes and the encoding.** The path, the time and the `etag` are not part of it. So the cache cannot give the bytes of an older file, and it cannot give the bytes of another answer. The server still reads a file for each request, as before.
5. **`tower-http` still chooses the encoding and writes the headers.** The cache runs a `CompressionLayer` of its own on the bytes of the file, so `accept-encoding` with `q` values, `*`, the status 406, `vary` and the files that are not compressed work as before. `etag` and `cache-control` do not change.
6. **Many first requests at the same time compress once.** One task compresses, the others wait for it. A client that goes away does not stop it. When it fails, the slot is removed and the request is compressed as before.
7. **Compression runs on the blocking threads of Tokio,** at most two files at the same time. Another file waits for its turn. The tasks that compress or that wait hold at most 32 MiB of plain bytes. Each request that waits also holds the file that it read, as each request did before, until the compressed bytes are there. A file that does not fit is compressed for that request as before, and a later request tries again.
8. **The memory has a limit:** 32 MiB of compressed bytes and 1024 entries. The entry that was used longest ago goes first. A file over 8 MiB is compressed for each request, as before.
9. **The development mode and `App::compression(false)` have no cache.**

No new public API and no new dependency.

## The ways that were looked at

Sizes and CPU time of the `brotli` and `gzip` programs on 2026-12-25, on an Apple silicon Mac under high load. The time includes the start of the program.

| File | Brotli 4 (before) | Brotli 6 (chosen) | Brotli 9 | Brotli 11 | gzip 6 | gzip 9 |
|---|---|---|---|---|---|---|
| WebAssembly, 370,930 bytes | 138,053; 12 ms | 129,835; 13 ms | 128,992; 24 ms | 115,477; 651 ms | 145,581; 19 ms | 145,136; 23 ms |
| Its JavaScript, 34,120 bytes | 6,653; 5 ms | 6,176; 4 ms | 6,116; 6 ms | 5,520; 38 ms | 6,586; 3 ms | 6,492; 4 ms |
| Surface CSS, 224,022 bytes | 29,086; 6 ms | 24,589; 6 ms | 23,463; 11 ms | 21,514; 256 ms | 26,714; 6 ms | 26,398; 7 ms |
| Surface JavaScript, 112,769 bytes | 30,351; 6 ms | 27,924; 7 ms | 27,508; 12 ms | 25,821; 127 ms | 29,631; 5 ms | 29,443; 6 ms |

| Way | For | Against |
|---|---|---|
| **At the first request** (chosen) | No work at the start. Only files that somebody asks for. Works for each file, also for those of another build or of `App::merge` (Surface). | The first request of each file waits for level 6: in the server, about 14 ms of CPU for the WebAssembly file with Brotli in place of 6 ms. |
| At the start | No request waits. | A host that scales to zero pays it at each cold start, also for files that nobody asks for, before or beside the first page. The server would have to walk `public/`, which has no size limit, and it does not know the routes of `App::merge`. |
| By `weave build` | No CPU on the server. Level 11 makes the WebAssembly file 11% smaller than level 6. | Level 11 is too slow for the two ways above. A file of `public/` can change after the build, so the server must check that a `.br` file belongs to its file. The files of Surface are not files of the build. It changes `weave-cli`. |

`weave build` can add files with level 11 later. The server then takes such a file when it belongs to the present bytes, and it keeps this cache for all other files. That needs its own design and issue. [ADR 0039](0039-brotli-files-at-build.md) adds this for the browser package.

## Measured in the server

The WebAssembly file of `surface-showcase` with Brotli, medians of 7 runs under high load. All files, gzip and the ranges are in [pull request 230](https://github.com/chrischeng-c4/weave/pull/230).

| | Before | After |
|---|---|---|
| CPU of the first request | 6.3 ms | 13.5 ms |
| CPU of each further request | 6.1 ms | 0.38 ms |
| CPU of 50 first requests at the same time | 297 ms | 36 ms |
| Largest memory, one request | 7.6 MB | 9.5 MB |
| Largest memory, 50 requests at the same time | 74 MB | 39 MB |

## Consequences

- A compressed static file has `content-length`, because its size is known. Before, it was sent in chunks. `HEAD` and 304 do not change.
- A request for a file in the cache still reads the file and makes its SHA-256.
- A new server process compresses again. There is nothing on disk.
- A middleware of `App::middleware` that rewrites a file of the package or of `public/` turns the cache off for that answer, and so does a cookie that it adds to any static file. The answer is compressed for each request. An answer below `/_surface/` has no such check: other bytes there are compressed and kept as another entry.

## Not in this work

Compressed files of `weave build` ([issue 240](https://github.com/chrischeng-c4/weave/issues/240)), levels for pages, zstd, a cache for the other routes of `App::merge`, and `cache-control` for plain names.
