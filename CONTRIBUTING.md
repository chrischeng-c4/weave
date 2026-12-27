# Contributing to weave

## Set up

1. Install Rust with [rustup](https://rustup.rs). The file `rust-toolchain.toml` selects the toolchain and the wasm target.
2. Clone the repo.
3. Run the checks in the next section.

## Checks

Run these checks before you open a pull request. Use Python 3.9 or newer
for the scripts.

```bash
export CARGO_TARGET_DIR=/tmp/cargo-target/weave
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
sh scripts/check-renderers.sh
python3 scripts/check-downstream.py
python3 scripts/check-browser.py
cargo check -p hello --lib --target wasm32-unknown-unknown --no-default-features --features hydrate --locked
cargo run --locked -p weave-cli -- build --manifest-path examples/hello/Cargo.toml
```

The [browser tests](docs/operations/README.md#browser-tests) need Chromium
or Google Chrome. The script discovers all packages with a browser marker
and verifies that each test passed. The markers are
`#[ignore = "needs Chromium"]`, `#[ignore = "needs Chromium or Firefox"]`
and `#[ignore = "needs any browser"]`. With `--browser firefox` the script
runs the tests of the last two in Firefox.
CI runs the tests of the last one in Safari too, after a push to `main`. Do not
run Safari tests on your own machine.
A new test has `needs Chromium or Firefox`. It has `needs Chromium` only for a
function that only Chromium has, with a comment that names it, or for a large
defect with its own issue, which the comment names.

On one computer, only a few tests have a browser at the same time. Set `WEAVE_BROWSER_LIMIT` to change the number ([ADR 0034](docs/adr/0034-browser-limit-and-cleanup.md)).

CI runs the workspace tests and has no coverage threshold. To measure
coverage locally (optional), see the
[coverage instructions](docs/operations/README.md#native-coverage).

## Rules

- Follow the order of work in [`AGENTS.md`](AGENTS.md): epic and issues, docs, Claude Design, tests, review, then merge.
- The repo follows the [Faberline standards](https://github.com/faberline/aw/tree/main/docs/standards).
- One pull request does one thing. Its body starts with `Closes #<n>` or `Refs #<n>` when an issue exists.
- A change to a public API needs a test and an update to `docs/architecture.md`.
- A design decision that is hard to reverse needs a record in `docs/adr/`.
