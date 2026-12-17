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

The `weave-native-coverage` CI artifact contains the raw LLVM per-file
summary (`llvm.json`) and an annotated inventory (`scope.json`). Each run
records its commit, target, compiler and Cargo flags. The aggregate gate
requires 95% line coverage with the workspace's default features.
Files containing test markers keep all their mapped lines in that gate.
The inventory distinguishes test support and marks browser-only DOM files
as unmeasured. Check the browser job separately for hydration and interaction.

## Environment variables

| Variable | Meaning | Default |
|---|---|---|
| `WEAVE_ADDR` | The address the server listens on. | `127.0.0.1:3000` |
| `WEAVE_PKG_DIR` | The folder with the `.wasm` file and its loader. | `pkg` |
| `WEAVE_PUBLIC_DIR` | The folder with the static files of the app. | `public` |
| `WEAVE_CHROMIUM` | Only for the browser tests: the browser program. | an installed Chromium or Google Chrome |
| `WEAVE_DEV_BUILD` | The build number of `weave dev`. It turns on the reload script. | not set |
