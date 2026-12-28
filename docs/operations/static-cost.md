# The cost of a compressed static file on the server

A benchmark measures what one static file costs on the server with
`accept-encoding`: the CPU time, the time on the clock and the memory. It calls
the router in the same process. It uses no network and no browser.

## Run it

It needs a folder with a built browser package. `weave build --release` makes
one; give the folder that has `<name>_bg.wasm` (and its `.br` files from
[ADR 0039](../adr/0039-brotli-files-at-build.md)). When the `.br` file is
present and valid, `first_cpu_ms` includes reading and verifying it instead of
compressing with Brotli level 6.

```sh
cargo bench -p weave --bench static_cost -- --package-dir <folder> --file wasm --encoding br
```

| Option | Meaning |
|---|---|
| `--package-dir <folder>` | The folder of the package. Without it, the program does nothing. |
| `--package <name>` | The name of the package. The default is `surface_showcase`. |
| `--file <which>` | `wasm` (the default), `package-js`, `surface-css` or `surface-js`. |
| `--encoding <value>` | The `accept-encoding` of the requests: `br` (the default), `gzip` or `identity`. |
| `--requests <number>` | The requests after the first, one after the other. The default is 50. |
| `--together <number>` | The requests at the same time on a new server. The default is 50. |

It is not a part of the required checks.

## Read the result

| Value | Meaning |
|---|---|
| `bytes` | The length of the body. |
| `first_ms`, `first_cpu_ms` | The first request of a server. |
| `next_ms`, `next_cpu_ms` | One request after the first: the median time and the mean CPU time. |
| `together_ms`, `together_cpu_ms` | All `--together` requests of a new server. |
| `max_rss_mb` | The largest memory of the process, over the whole run. |

The CPU time is the user and system time of the process. A busy machine changes
it less than the time on a clock. To compare two versions, build each one, copy
its program from the build folder, and run the two in turn several times. Each
run measures one file and one encoding, so `max_rss_mb` is of that case.

`max_rss_mb` is one peak for the whole run, so with the defaults it is that of
the `--together` requests. For the memory of one request, run with
`--requests 0 --together 0`.
