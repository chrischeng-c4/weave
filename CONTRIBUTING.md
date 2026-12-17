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
or Google Chrome. The script discovers all packages that mark tests with
`#[ignore = "needs Chromium"]` and verifies that each test passed.

CI requires 100% function coverage and at least 95% each for lines, branches
and conditions across the native workspace. See the
[coverage instructions](docs/operations/README.md#native-coverage) for the
compiler versions, local commands and missing-condition report.

## Rules

- The repo follows the [Faberline standards](https://github.com/faberline/aw/tree/main/docs/standards).
- One pull request does one thing. Its body starts with `Closes #<n>` or `Refs #<n>` when an issue exists.
- A change to a public API needs a test and an update to `docs/architecture.md`.
- A design decision that is hard to reverse needs a record in `docs/adr/`.
