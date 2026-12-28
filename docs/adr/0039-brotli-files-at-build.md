# ADR 0039: `weave build --release` writes Brotli 11 files for the browser package

Status: accepted (2026-12-28, [issue 240](https://github.com/chrischeng-c4/weave/issues/240), epic [168](https://github.com/chrischeng-c4/weave/issues/168))

## Context

[ADR 0036](0036-compress-static-files-once.md) compresses each static file one time at its first request, with Brotli level 6. Level 11 is too slow to run on a request or at server startup. In ADR 0036, the `brotli` program at level 11 made the WebAssembly file of `surface-showcase` 11% smaller than level 6, and the JavaScript file 11% smaller.

`weave build --release` already makes the browser package once before deployment. It can write the level 11 files beside the plain files, and the server can send them directly after checking that they match.

## Decisions

1. **`weave build --release` writes `<file>.br` beside each file of the staging folder,** after `wasm-opt` and before `Staging::publish`: the JavaScript, the WebAssembly and the files of `snippets/`. It uses Brotli level 11 and window 22. It writes no `.br` file when the compressed bytes are not smaller than the file. A build without `--release` and `weave dev` write none.
2. **The `.br` files are part of the hash of the package folder,** like every other file in it. A folder with a damaged `.br` file does not match its hash, and the next build replaces it.
3. **The line `browser file:` reports what a browser downloads.** It now names Brotli level 11 and prints the length of the compressed bytes from that same compression, with no second compression. When the file does not become smaller, no `.br` file is written, and the line still has the length of level 11. The warning limit stays 300,000 bytes.
4. **Only the cache of ADR 0036 uses a `.br` file.** On a miss for Brotli, its single task looks for `<file>.br` beside the file that was read, and reads it instead of compressing. The cache key is the SHA-256 of the plain bytes, the encoding, and the path of the possible `.br` file (`None` for `public/` and Surface). So a file of `/_weave/` and the same bytes from `public/` or from an older package folder without a `.br` file each have their own entry; the bytes still decide whether an entry is right. Everything else stays the same: the negotiation by `tower-http`, `etag`, `vary`, `cache-control`, the limits, one task for many concurrent requests, and gzip.
5. **A `.br` file belongs to its file when it decompresses to the exact bytes that the server read.** The server verifies that once per cache entry, on a blocking thread. No list, timestamp or name is trusted. The check enforces these limits:
   - The path must be a plain file (opening a pipe would block).
   - Its size must be smaller than the plain file, and the read is capped below that size.
   - Decoding uses `BrotliState::new_strict`, which rejects large-window streams that browsers cannot read (not in RFC 7932).
   - Decoding compares bytes as it produces them, and stops as soon as the output is longer than the plain file or a byte differs.
   - A stream that ends early, or that has bytes after its end, is refused. Because `brotli::Decompressor` does not report every case of bytes after the end (for example, right at its buffer boundary), the server decodes with `BrotliDecompressStream` and checks that all input bytes were consumed.
6. **When the check fails, the server compresses with level 6 as before,** and writes one line to standard error naming the `.br` file and stating that it compresses the file instead. A missing `.br` file is normal and writes nothing.
7. **Only the files of `/_weave/` use `.br` files.** `App::compression(false)` and the development mode have no cache, so they never use a `.br` file.
8. **A request for a `.br` name itself** receives the file like any other file of the folder. Nothing points to it.
9. **`brotli` becomes an optional dependency of `weave`, enabled only by the `ssr` feature.** The browser target (`hydrate`) does not depend on it. `brotli` is already in `Cargo.lock` through `tower-http`, so `Cargo.lock` gets no new package.

No new public API and no new package in `Cargo.lock`.

## The ways that were looked at

| Way | For | Against |
|---|---|---|
| **Precompress in `weave build --release`, verify on read** (chosen) | Level 11 compression runs once at build time. The server skips compression when the `.br` file matches. A stale, broken or replaced `.br` file can never be sent. | The server still reads the plain file and decompresses the `.br` file once per cache entry. |
| Trust a manifest list or timestamp | Skips decompression on the first request. | Files on disk can change after the build. A mismatch would serve wrong bytes. |
| Precompress `public/` at build time | Smaller files for app assets too. | `public/` is a source folder of the app, and a build does not write into it. |
| Precompress Surface assets | Smaller stylesheet and script for Surface. | Surface assets are not files of the build; `weave_surface::assets_router` provides their bytes. |

## Measured

Measured on 2026-12-28 on an Apple silicon Mac, with `examples/surface-showcase` (`--wasm-opt require --locked`, warm Cargo cache, alternating 3 before / 3 after builds, and alternating 5 before / 5 after `static_cost` runs on the same package).

| Build (`weave build --release`, median of 3) | Before | After | Delta |
|---|---|---|---|
| Wall time | 777.4 ms | 1,049.9 ms | +272.5 ms |
| CPU time | 1,692.1 ms | 1,975.7 ms | +283.7 ms |

| `static_cost` (`encoding=br`, median of 5) | `wasm` before | `wasm` after | `package-js` before | `package-js` after |
|---|---|---|---|---|
| `bytes` | 80,158 | 72,196 (-9.9%) | 6,152 | 5,504 (-10.5%) |
| `first_ms` | 7.45 | 1.20 | 0.94 | 0.34 |
| `first_cpu_ms` | 7.40 | 1.21 | 0.97 | 0.37 |
| `next_ms` | 0.17 | 0.18 | 0.07 | 0.07 |
| `next_cpu_ms` | 0.19 | 0.20 | 0.07 | 0.08 |
| `together_ms` (50 requests) | 9.99 | 3.53 | 2.17 | 2.09 |
| `together_cpu_ms` (50 requests) | 23.64 | 19.43 | 8.69 | 8.54 |
| `max_rss_mb` (50 requests) | 28.6 | 17.6 | 11.5 | 8.2 |
| `max_rss_mb` (1 request) | 7.9 | 4.4 | 6.6 | 4.0 |

## Consequences

- A release build takes longer because it compresses the browser package with Brotli level 11.
- A static export copies the hash folder, so it includes the `.br` files beside their plain files. The names match what `brotli_static` of nginx and `precompressed` of Caddy look for. A host without that setting ignores them.
- The server reads and verifies a `.br` file once per cache entry; later requests serve it from memory.
- A new server process verifies the `.br` file again when the first request arrives.
- A `.br` file is not used when the plain file is over 8 MiB, when more than 32 MiB of plain bytes are waiting in the cache, or for an answer that a middleware changed or marked with a cookie, `private`, `no-store`, `vary: cookie` or `vary: *`. Those answers are compressed as before.

## Not in this work

- **`public/`:** it is a source folder of the app, and a build does not write into it. So a file there that changes after the build has no stale `.br` file. It keeps level 6.
- **The files of Surface:** they are not files of the build; `weave_surface::assets_router` gives their bytes. They keep level 6. In ADR 0036, level 11 would save about 3 KB for the stylesheet.
- gzip files, zstd, and compression levels for pages.
