# weave

Weave is a Rust web framework. The server renders every page. Only the components that you mark as islands run in the browser, as WebAssembly. A page without an island sends no JavaScript.

The server is a Rust program built on axum. There is no Node.js.

## Status

This is version 0.2. The API can change.
The [roadmap](docs/roadmap.md) gives the versions from the MVP to 1.0.

## Quick start

Run an example app:

```bash
rustup target add wasm32-unknown-unknown
export CARGO_TARGET_DIR=/tmp/cargo-target/weave-main
cargo run -p weave-cli -- dev --manifest-path examples/hello/Cargo.toml
```

Then open `http://127.0.0.1:3000/`.

- `/` is a plain page. It has no `<script>` when you run the server without `weave dev`.
- `/blog/abc` shows the path parameter `abc`.
- `/counter` has one island. The button counts in the browser.

[`examples/guide`](examples/guide) shows the other features: a layout in a folder, a catch-all route, static files, the 404 page and the error page, a redirect, a query parameter and a component.

`weave dev` builds the app and runs it. It watches `src/`, `public/`, `Cargo.toml` and `build.rs` of the app.
After a change it builds again, starts the server again, and the browser loads the page again.
If the build fails, the server that runs stays.

- `weave dev --watch <path>` watches one more file or folder. Use it for a crate that the app depends on.
- `weave dev --no-watch` builds and runs one time.

`weave build` only builds, and prints the command that starts the server.

## An app

```
my-app/
  Cargo.toml              crate-type = ["cdylib", "rlib"]; features `ssr` (default) and `hydrate`
  build.rs                weave_build::generate();
  src/lib.rs              weave::app!();
  src/main.rs             weave::serve(my_app::app()).await
  src/routes/_layout.rs   the HTML around every page
  src/routes/_404.rs      the page for a path without a page
  src/routes/_error.rs    the page for a page function that failed
  src/routes/index.rs     /
  src/routes/blog/[slug].rs       /blog/{slug}
  src/routes/docs/_layout.rs      the layout of the pages below /docs
  src/routes/docs/[...path].rs    /docs/{*path}
  src/islands/counter.rs  an island
  public/style.css        /style.css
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

Rules of the routes:

- A `_layout.rs` in a folder wraps the pages of that folder and of the folders below it. The layout of an outer folder wraps the layout of an inner folder.
- `[name].rs` takes one part of the path. `[...name].rs` takes the rest of the path, with at least one part. Read both with `request.param("name")`.
- A page function returns `View`, `PageResult` or `Result<View, E>`. For `Err`, and for a panic, the browser gets the page of `_error.rs` with the status 500. The message goes only to the standard error stream of the server.
- A page sets a response header with `PageResult::from(view).header("cache-control", "no-store")`. Call `header` again for another header. A view, a redirect and the 404 page send the headers. A static file and the error page do not.
- `_404.rs` and `_error.rs` are in `src/routes`, not in a folder below it. They have the same `page` function as a route, and the root layout wraps them.
- A file in `public/` is served from the root of the site. A page has priority over a file. When a route with a parameter matches the path and its page returns `PageResult::NotFound`, the server sends the file. The server does not serve a file with a name that starts with `.`.
- A static file and a file of the browser package have an `etag`. The tag comes from the size and the modification time of the file. A request with that tag in `if-none-match` gets the status 304 without a body.
- The server compresses a response with Brotli or gzip when the request accepts it, and sends `vary: accept-encoding`. It does not compress an image, except SVG. Turn it off with `App::compression(false)`, for example when a proxy in front of the server compresses.
- Add your own axum routes with `App::merge(router)`. The compression applies to them. It does not apply to a route that you add after `App::into_router`.

The head of the document:

```rust
use weave::{Head, HeadProps, PageRequest, View, view};

pub async fn page(_request: PageRequest) -> View {
    view! {
        <Head>
            <html lang="de"/>
            <title>"About"</title>
            <meta name="description" content="About this site."/>
            <link rel="canonical" href="/about"/>
        </Head>
        <h1>"About"</h1>
    }
}
```

- `Head` puts its children into the `<head>` element of the root layout. A page, a layout and a component can use it. It does nothing inside an island.
- These replace an element of the same kind: `<title>`, `<base>`, `<meta charset>`, `<meta>` with the same `name`, `property` or `http-equiv`, and `<link rel="canonical">`. The page wins over a layout, and an inner layout wins over an outer layout. All other elements are added.
- `<html>` inside `Head` gives its attributes to the `<html>` element of the document.
- The text of a `<script>` is not escaped, so JSON-LD keeps its quotes. The renderer writes `</` as `<\/`, so the text cannot close the script.

The server reads these environment variables:

| Variable | Default | Meaning |
|---|---|---|
| `WEAVE_ADDR` | `127.0.0.1:3000` | The address of the server |
| `WEAVE_PKG_DIR` | `pkg` | The folder with the browser package. `weave build` prints it. |
| `WEAVE_PUBLIC_DIR` | `public` | The folder with the static files. `weave dev` sets it to the `public` folder of the app. |
| `WEAVE_DEV_BUILD` | not set | `weave dev` sets it. Every page then gets the script that loads the page again after a build. Do not set it in production. |

## Not in the MVP

- Streaming SSR
- Server functions
- True hydration. An island builds its DOM nodes again in the browser and replaces the server HTML.
- Hot module replacement. `weave dev` loads the whole page again, so the state of the islands is lost.
- Static generation (SSG, ISR)
- A CSS pipeline. Static files in `public/` are served as they are.
- State that islands share
- Form actions
- Middleware. Use `App::into_router` and add axum layers yourself.
- Asset names with a content hash, `cache-control` for static files, and `last-modified`.
- `weave upgrade` and `weave issue`

## Documents

- [Architecture](docs/architecture.md)
- [Roadmap](docs/roadmap.md)
- [ADR 0001: SSR with islands](docs/adr/0001-ssr-islands.md)
- [ADR 0002: reload in `weave dev`](docs/adr/0002-dev-reload.md)
- [Contributing](CONTRIBUTING.md)

## License

MIT. See [LICENSE](LICENSE).
