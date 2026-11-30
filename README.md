# weave

Weave is a Rust web framework. The server renders every page. Only the components that you mark as islands run in the browser, as WebAssembly. A page without an island sends no JavaScript.

The server is a Rust program built on axum. There is no Node.js.

## Status

This is the MVP. The API can change.
The [roadmap](docs/roadmap.md) gives the versions from the MVP to 1.0.

## Quick start

Run the example app:

```bash
rustup target add wasm32-unknown-unknown
export CARGO_TARGET_DIR=/tmp/cargo-target/weave-main
cargo run -p weave-cli -- dev --manifest-path examples/hello/Cargo.toml
```

Then open `http://127.0.0.1:3000/`.

- `/` is a plain page. It has no `<script>`.
- `/blog/abc` shows the path parameter `abc`.
- `/counter` has one island. The button counts in the browser.

`weave dev` builds the app and runs it. It does not watch the files.
`weave build` only builds, and prints the command that starts the server.

## An app

```
my-app/
  Cargo.toml              crate-type = ["cdylib", "rlib"]; features `ssr` (default) and `hydrate`
  build.rs                weave_build::generate();
  src/lib.rs              weave::app!();
  src/main.rs             weave::serve(my_app::app()).await
  src/routes/_layout.rs   the HTML around every page
  src/routes/index.rs     /
  src/routes/blog/[slug].rs   /blog/{slug}
  src/islands/counter.rs  an island
```

[`examples/hello`](examples/hello) is a complete app. Copy its `Cargo.toml`, `build.rs`, `src/lib.rs` and `src/main.rs`.

A page is an `async` function in a route file:

```rust
use weave::{PageRequest, View, view};

pub async fn page(request: PageRequest) -> View {
    let name = request.query("name").unwrap_or("world").to_owned();
    view! {
        <h1>"Hello, " {name}</h1>
    }
}
```

An island is a function with `#[island]` in `src/islands`:

```rust
use weave::{View, island, signal, view};

#[island]
pub fn Counter(initial: i32) -> View {
    let (count, set_count) = signal(initial);
    view! {
        <button on:click=move |_| set_count.update(|count| *count += 1)>
            "Count: " {count}
        </button>
    }
}
```

A page uses it as a tag. Import the function and its props struct:

```rust
use crate::islands::counter::{Counter, CounterProps};

view! { <Counter initial=3/> }
```

Rules of `view!`:

- Text is a string literal: `<p>"text"</p>`.
- `{expr}` inserts a value. The renderer escapes text and attribute values.
- A lowercase tag is an HTML element. An uppercase tag is a component (`#[component]`) or an island.
- `on:click=handler` adds an event listener. It works only inside an island.

The server reads two environment variables:

| Variable | Default | Meaning |
|---|---|---|
| `WEAVE_ADDR` | `127.0.0.1:3000` | The address of the server |
| `WEAVE_PKG_DIR` | `pkg` | The folder with the browser package. `weave build` prints it. |

## Not in the MVP

- Streaming SSR
- Server functions
- True hydration. An island builds its DOM nodes again in the browser and replaces the server HTML.
- Hot reload and file watch
- Nested layouts. Only `src/routes/_layout.rs` is a layout.
- Catch-all routes
- Static generation (SSG, ISR)
- A CSS pipeline and static files of the app
- State that islands share
- Form actions
- Middleware. Use `App::into_router` and add axum layers yourself.
- `weave upgrade` and `weave issue`

## Documents

- [Architecture](docs/architecture.md)
- [Roadmap](docs/roadmap.md)
- [ADR 0001: SSR with islands](docs/adr/0001-ssr-islands.md)
- [Contributing](CONTRIBUTING.md)

## License

MIT. See [LICENSE](LICENSE).
