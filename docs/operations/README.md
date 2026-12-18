# Operations

## Build and run an app

```bash
weave build --manifest-path path/to/app/Cargo.toml
weave dev --manifest-path path/to/app/Cargo.toml
```

`weave dev` builds the app, then runs the server with `WEAVE_PKG_DIR` set to the package folder and `WEAVE_PUBLIC_DIR` set to the `public` folder of the app.
It watches the files of the app. After a change it builds again and starts the server again, and the browser loads the page again.

- `--watch <path>` adds a file or a folder to the watch. You can give it more than one time.
- `--no-watch` builds and runs one time.
- A `public` folder that you make while `weave dev` runs is not watched. Start `weave dev` again.
- If you stop `weave dev` with a signal other than the interrupt of the terminal, the server process can stay. Stop it yourself.

In production, start the server binary yourself. Set `WEAVE_PKG_DIR` and `WEAVE_PUBLIC_DIR`, and do not set `WEAVE_DEV_BUILD`.

## Browser tests

The tests that drive a browser are ignored by `cargo test`. Run them with a Chromium or a Google Chrome that is installed on the machine:

```bash
rustup target add wasm32-unknown-unknown
CARGO_TARGET_DIR=/tmp/cargo-target/weave python3 scripts/check-browser.py
```

The test program looks for `chromium` or `google-chrome` in `PATH`, then for the application on macOS. Set `WEAVE_CHROMIUM` to use another program. Each test starts its own browser with a new, empty profile. It does not use your profile. No browser is downloaded.

CI uses the same script in `test: browser`. It finds packages with
`#[ignore = "needs Chromium"]`, runs their suites, and checks each marked
test against the results. The hello and Surface examples build their Wasm
from the current checkout.

### Compact console

For [#37](https://github.com/faberline/weave/issues/37), check the console
at 320, 390, 768 and 1280 CSS pixels before and after resizing the same tab.
Check both overlay scrollbars and scrollbars that reserve space.
Compare the document's scroll width and the main region's right edge with
`document.documentElement.clientWidth`. The window's `innerWidth` also
includes the space taken by a vertical scrollbar.

The app bar actions and the snackbar must fit the space left by the
scrollbar. A table or a tab strip can scroll inside its own bounds.
The document itself must have no horizontal overflow. The drawer,
navigation links and the current form state must survive resizing.

## Surface consumer check

Run `python3 scripts/check-downstream.py` from the Weave root with the
Wasm target installed. CI runs it in the Wasm job. It creates a temporary
Cargo workspace and resolves a fresh lockfile. Only `weave` and
`weave-surface` come from this checkout. It checks the Surface Git sources,
compiles a date picker, and serves the matching CSS and custom elements
under `/ops/demo`. The browser build uses the `html` feature alone.
Both web builds reject desktop and GPU dependencies.

To reproduce a release, pin Weave by its Git revision. For direct Surface
dependencies, copy the exact Git URL and revision from the
[Weave manifest](../../Cargo.toml) at that commit. Use `weave-surface/ssr`
for the server, `weave-surface/html` for Wasm and
`default-features = false, features = ["desktop"]` for a desktop-only client.

## Native coverage

The [coverage check](../../scripts/check-coverage.py) runs the same native
tests twice, with the same packages and features. Each metric has its own
required minimum across the selected packages.

| Metric | Minimum | Measurement |
|---|---:|---|
| Functions | 100% | LLVM functions executed at least once, including mapped closures. |
| Lines | 95% | Executed lines divided by all mapped lines. |
| Branches | 95% | Covered branch outcomes divided by LLVM's reported branch count. |
| Conditions | 95% | Source conditions observed with both true and false outcomes divided by the number of mapped conditions. |

The project compiler supplies functions and lines. A pinned nightly supplies
branch records. A condition is one LLVM branch region identified by its file
and start and end coordinates. Observations across generic instantiations at
one source location count together. A condition observed only one way gets
no credit. For example, exercising `a && b` with only `false && _` and
`true && true` still leaves the false outcome of `b` untested.
Only compiler-mapped decisions are measurable. This check does not measure
MC/DC or prove that the tests assert the right result.

The check compares integer counts before rounding. Missing reports, different
file sets, empty aggregate denominators and any unmet minimum fail the job.
The `weave-native-coverage` artifact keeps the stable LLVM summary
(`llvm.json`), the nightly export (`llvm-branches.json`) and the combined
`scope.json`. Read the `gate` field in `scope.json` for the four results.
The `totals` field preserves the stable export. Each measured file lists its counts and
`conditions.gaps` with source spans and missing outcomes. Labels for test
helpers and files with inline tests do not change the denominator.

The required `gate` job checks that `test-workspace` succeeded. The default
workspace features cover native code. Browser-only DOM code, JavaScript
and Wasm behavior need the separate browser job. The instrumented tests run
nested compiler diagnostics through Rust 1.99.1 so the compile-fail fixtures
use the same spans as the ordinary build.

### Checking behavior across state changes

For [#28](https://github.com/faberline/weave/issues/28), exercise both
outcomes using the same handler or controller when the input can vary at
runtime. Check the observable result after each change. For a desktop
view this includes the installed tree, focus and the action count. For
server rendering it includes the response status, body and headers.

The LLVM export can contain several records for one source condition.
Compare the combined result with the positions where at least one record
contains both outcomes. A difference can come from separate test binaries
or a type-dependent check such as `is_bool::<T>()`. This comparison is a
diagnostic. The four required thresholds above still use the same counts.

To reproduce CI, install `cargo-llvm-cov` 0.9.4 and the two LLVM components,
then run the check from the workspace root.

```sh
export CARGO_TARGET_DIR=/tmp/cargo-target/weave
rustup component add llvm-tools-preview --toolchain 1.99.1
rustup toolchain install nightly-2026-11-15 --profile minimal --component llvm-tools-preview --no-self-update
python3 -B scripts/test_coverage_gate.py
python3 -B scripts/check-coverage.py --workspace --locked
```

Read the results under `$RUNNER_TEMP/coverage` in CI or `$CARGO_TARGET_DIR/coverage`
locally.

## Environment variables

| Variable | Meaning | Default |
|---|---|---|
| `WEAVE_ADDR` | The address the server listens on. | `127.0.0.1:3000` |
| `WEAVE_PKG_DIR` | The folder with the `.wasm` file and its loader. | `pkg` |
| `WEAVE_PUBLIC_DIR` | The folder with the static files of the app. | `public` |
| `WEAVE_CHROMIUM` | Only for the browser tests: the browser program. | an installed Chromium or Google Chrome |
| `WEAVE_DEV_BUILD` | The build number of `weave dev`. It turns on the reload script. | not set |
