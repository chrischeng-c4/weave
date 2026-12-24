# The cost of a page on the server

A benchmark measures what one GET request of a page costs on the server: the
allocations, the bytes that they ask for and the user CPU time. It calls the
router in the same process. It uses no network and no browser.

## Run it

```sh
cargo bench -p weave --bench render_cost
```

It is not a part of the required checks, because a time on a shared runner is
not stable.

The pages are in `crates/weave/tests/render_cost/pages.rs`:

| Page | What it has |
|---|---|
| `small` | A short static page. |
| `table` | A table with 1,000 rows. |
| `islands` | 50 islands with props. |
| `suspense` | Five `<Suspense>` parts that are ready and five that stream. |
| `surface` | 20 cards with a field and a button, and a table with 100 rows, all from `weave-surface`. |

Each page has the same layout.

## Read the result

Each page has three lines:

- `build`: the page function makes its view.
- `render`: the layout function puts its view around that view, and the
  renderer writes both to HTML, without the server. The content of a
  `<Suspense>` part that waits is not in it.
- `request`: the whole GET request through the router, with all parts.

`allocations` counts each allocation and each reallocation. `bytes` is the sum
of the sizes that they ask for, not the memory that the process holds. The two
numbers do not change with the load of the machine. They are the main numbers.

The time is the user CPU time of one request: the median, the lowest and the
highest of the runs. A busy machine or a slower CPU core still changes it. To
compare two versions, build each one, copy its program from the build folder,
and run the two in turn several times with `--runs 1`.

## Options

Give them after `--`:

| Option | Meaning |
|---|---|
| `--page <name>` | Only this page. |
| `--runs <number>` | The number of runs for the time. The default is 5. |
| `--requests <number>` | Only do the requests, without any count, for a profiler. |

To find the functions that cost most, run one page with `--requests` and a
large number, and attach a profiler, for example `sample <pid>` on macOS.

## The test

`crates/weave/tests/render_cost/main.rs` runs with the other tests. It checks
two things on each page:

- The bytes of the answer. It compares their length and SHA-256. The IDs of
  `<Suspense>` parts are different in each answer, so it replaces them first.
- The number of allocations has a limit. The limit has room, so a small change
  passes and a large step back fails.

A change of the HTML on purpose, for example of a new Surface revision, changes
the length and the SHA-256. Run the test with `WRITE_PAGES=<folder>` before and
after the change, and compare the files. Then put the new values in the test.
