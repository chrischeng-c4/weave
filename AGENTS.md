# Weave repository instructions

Weave is a Cargo workspace: a Rust web framework that renders pages on the server and runs only islands in the browser.

## Order of work

Every change follows this order. A step starts when the step before it is complete.

1. Epic and issues. Each iteration is one GitHub epic. Each piece of work is a sub-issue of that epic.
   The epic states the goal, the scope and the order of the work.
   Each issue states the acceptance criteria that a test can check.
   Look for an open epic or issue that already covers the work first.
2. Docs. Update `docs/` before the code. It holds the specification, the design and the reason for each important decision.
   For example: `docs/architecture.md`, `docs/adr/` or `docs/roadmap.md`.
3. Claude Design. If the change is visible to a user (a screen, layout, style, component or state), update the design canvas first. The maintainer confirms the canvas before the code.
   Weave has no interface of its own. The look of a component is designed on the Surface canvas, `Surface Design`, in Claude Design.
   If nothing visible changes, skip this step and say so in the pull request.
4. TDD. Write the tests first and run them. They must fail because the behavior is missing.
   Then write the code that makes them pass. Commit the tests before the code.
   A bug fix starts with a test that shows the bug. Do not weaken or remove a test.
5. Review. A reviewer who did not write the code checks the diff, the tests and the steps before them: the issue, the docs and the design.
   Fix every finding. The review passes only when no finding stays open.
6. Merge. Merge only when the required checks pass and the review has passed.

- A change with no effect on behavior (docs, comments, format) needs no new test.
- If a later step shows that an earlier one is wrong, fix the earlier one first.
- Do not write a personal path, a private host, an e-mail address or a private project detail in an issue, a commit or a pull request.

## Output style

- Write in the user's language. Keep paths, commands and exact output contracts intact.
- Use short sentences in the active voice. Put one idea in each sentence.
- Report what changed, what passed, what is unknown and the next action.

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
  - `cargo test -p weave-browser-test -p weave-cli -p todos -p hello -p events -p guide -p approvals -p console -p qualify --locked -- --include-ignored`. It needs Chromium or Google Chrome, and `wasm-opt` of binaryen. If the machine has none, say so.
  - `cargo check -p hello --lib --target wasm32-unknown-unknown --no-default-features --features hydrate --locked`
- `WEAVE_BROWSER_LIMIT` says how many tests on the computer can have a browser at the same time ([ADR 0034](docs/adr/0034-browser-limit-and-cleanup.md)). Do not raise it on a computer that others use.
- A test that needs a browser has a marker that says which one: `#[ignore = "needs Chromium"]`, `#[ignore = "needs Chromium or Firefox"]` or `#[ignore = "needs any browser"]`. "Any browser" is for Safari too. The default is `needs Chromium or Firefox`: `needs Chromium` is only for a function that only Chromium has, with a comment above the marker that names it, or for a test of a large defect that has its own issue, which the comment names. A failure in Firefox alone is not a reason. CI runs all of them in the job `test: browser`, those for Firefox also in `test: browser (firefox)`, and those for any browser also in `test: browser (safari)` after a push to `main`. Do not run Safari tests on your own machine. `scripts/check-browser.py` fails for another marker.
- Code that runs only in the browser is behind `cfg(target_arch = "wasm32")`. The native tests do not run it.
  If you change it, build the example with `weave build` and say whether you checked it in a browser.
- Do not delete or weaken a test to make it pass.
