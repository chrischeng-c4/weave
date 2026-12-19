# Weave repository instructions

Weave is a Cargo workspace: a Rust web framework that renders pages on the server and runs only islands in the browser.

## Output style

- Write in the user's language. Keep paths, commands and exact output contracts intact.
- Use short sentences in the active voice. Put one idea in each sentence.
- Report what changed, what passed, what is unknown and the next action.

## Order of work

Every change follows this order.

1. Issue. Open a GitHub issue first with `gh issue create`.
   It states the goal, the scope and the acceptance criteria that a test can check.
   Look for an open issue that already covers the work first.
2. Docs. Update `docs/` so that it describes the change. Do this before the code.
   For example: `docs/architecture.md`, `docs/adr/` or `docs/roadmap.md`.
3. Stitch. If the change is visible to a user (a screen, layout, style, component or state), update the design in the Stitch project "Weave Design".
   If nothing visible changes, skip this step and say so in the pull request.
4. TDD. Write the tests first and run them. They must fail because the behavior is missing.
   Then write the code that makes them pass. Commit the tests before the code.
   A bug fix starts with a test that shows the bug. Do not weaken or remove a test.

- A change with no effect on behavior (docs, comments, format) needs no new test.
- If a later step shows that an earlier one is wrong, fix the earlier one first.
- Do not write a personal path, a private host, an e-mail address or a private project detail in an issue, a commit or a pull request.

## Scope

- `docs/architecture.md` describes the crates and the data flow. Keep it true when a crate changes.
- Keep the "Not in the MVP" list in `README.md` true. Update it when a feature lands.
- Do not write a secret, a token, a private host name, an e-mail address or a personal path in this repo.

## Rust

- Layout: [Rust layout standard](https://github.com/faberline/aw/blob/main/docs/standards/rust-layout.md).
  Every crate is directly below `crates/`. `lib.rs` holds only `mod` and `pub use`. Do not add a `mod.rs`.
- Build output stays out of the repo. Set `CARGO_TARGET_DIR` to a folder below `/tmp` for every Cargo command.
- The toolchain is the one in `rust-toolchain.toml`. Use the `cargo` that rustup provides, so that file applies.
- Before a commit, run:
  - `cargo fmt --all -- --check`
  - `cargo clippy --workspace --all-targets --locked -- -D warnings`
  - `cargo test --workspace --locked`
  - `cargo test -p weave-browser-test -p todos -p hello --locked -- --include-ignored`. It needs Chromium or Google Chrome, and `wasm-opt` of binaryen. If the machine has none, say so.
  - `cargo check -p hello --lib --target wasm32-unknown-unknown --no-default-features --features hydrate --locked`
- A test that needs a browser has `#[ignore = "needs Chromium"]`. CI runs it in the job `test: browser`.
- Code that runs only in the browser is behind `cfg(target_arch = "wasm32")`. The native tests do not run it.
  If you change it, build the example with `weave build` and say whether you checked it in a browser.
- Do not delete or weaken a test to make it pass.
