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

For [#37](https://github.com/chrischeng-c4/weave/issues/37), check the console
at 320, 390, 768 and 1280 CSS pixels before and after resizing the same tab.
Check both overlay scrollbars and scrollbars that reserve space.
Compare the document's scroll width and the main region's right edge with
`document.documentElement.clientWidth`. The window's `innerWidth` also
includes the space taken by a vertical scrollbar.

The app bar actions and the snackbar must fit the space left by the
scrollbar. A table or a tab strip can scroll inside its own bounds.
The document itself must have no horizontal overflow. The drawer,
navigation links and the current form state must survive resizing.

## Upgrading to v0.3.0

Use the Surface v0.1.138 revision in this workspace's `Cargo.toml` for
every direct Surface dependency. Rebuild the server and the browser
package together so the HTML uses the matching hashed asset URLs.

Enhanced form submissions can update pages with islands in place. A swap
remounts the islands it replaces. Islands outside the replaced region
keep their state. Use `data-weave-reload` on forms that need full navigation,
redirect to a different origin or can take longer than 60 seconds.
See [the form lifecycle](../adr/0011-server-functions-and-progressive-forms.md).

Desktop applications can use the animation frame hook to request a new
view. Keep the stable IDs of interactive controls across frames so a held
Space key activates the current binding on release. Moving focus away
cancels the pending activation.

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

CI runs the workspace tests (`cargo test --workspace --locked`) and has no
coverage threshold. The `test: workspace` job does not measure coverage.

The compiler maps executable lines. One visit counts even when the other
outcome of a decision is missing.

The required `gate` job checks that `test-workspace` succeeded. The default
workspace features cover native code. Browser-only DOM code, JavaScript
and Wasm behavior need the separate browser job.

To measure native coverage locally (optional, not run in CI) with Rust 1.99.1
and `cargo-llvm-cov` 0.9.4, use these commands from the workspace root.

```sh
export CARGO_TARGET_DIR=/tmp/cargo-target/weave
rustup component add llvm-tools-preview --toolchain 1.99.1
cargo llvm-cov --workspace --locked
```

### Checking behavior across state changes

For [#28](https://github.com/chrischeng-c4/weave/issues/28), exercise both
outcomes using the same handler or controller when the input can vary at
runtime. Check the observable result after each change. For a desktop
view this includes the installed tree, focus and the action count. For
server rendering it includes the response status, body and headers.

## Environment variables

| Variable | Meaning | Default |
|---|---|---|
| `WEAVE_ADDR` | The address the server listens on. | `127.0.0.1:3000` |
| `WEAVE_PKG_DIR` | The folder with the `.wasm` file and its loader. | `pkg` |
| `WEAVE_PUBLIC_DIR` | The folder with the static files of the app. | `public` |
| `WEAVE_CHROMIUM` | Only for the browser tests: the browser program. | an installed Chromium or Google Chrome |
| `WEAVE_DEV_BUILD` | The build number of `weave dev`. It turns on the reload script. | not set |
