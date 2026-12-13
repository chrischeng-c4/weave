# Contributing to weave

## Set up

1. Install Rust with [rustup](https://rustup.rs). The file `rust-toolchain.toml` selects the toolchain and the wasm target.
2. Clone the repo.
3. Run the checks in the next section.

## Checks

Run these commands before you open a pull request. CI runs the same commands.

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo test -p weave-browser-test -p todos --locked -- --include-ignored
cargo check -p hello --lib --target wasm32-unknown-unknown --no-default-features --features hydrate --locked
cargo run --locked -p weave-cli -- build --manifest-path examples/hello/Cargo.toml
```

The line with `--include-ignored` runs the [browser tests](docs/operations/README.md#browser-tests). It needs Chromium or Google Chrome.

## Rules

- The repo follows the [Faberline standards](https://github.com/faberline/aw/tree/main/docs/standards).
- One pull request does one thing. Its body starts with `Closes #<n>` or `Refs #<n>` when an issue exists.
- A change to a public API needs a test and an update to `docs/architecture.md`.
- A design decision that is hard to reverse needs a record in `docs/adr/`.
