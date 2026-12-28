# weave

Weave is a Rust web framework. The server renders every page. Components that you mark as islands run in the browser as WebAssembly. Pages without islands skip the WebAssembly loader. Eligible [POST forms](#forms-and-data) can still use a small script for in-place updates.

The server is a Rust program built on axum. There is no Node.js.

## Status

See [Cargo.toml](Cargo.toml) for the workspace version and [GitHub Releases](https://github.com/chrischeng-c4/weave/releases) for published versions. The API can change.
The [roadmap](docs/roadmap.md) tracks development milestones through 1.0.

## Desktop (experimental)

`weave-desktop` is a prototype. It lets a native app keep its state in Weave signals and draw its UI with the [Surface](https://github.com/chrischeng-c4/surface) component library. Its API can change, and it can also be removed.

An app can also register hooks of the Surface app loop (including a hook on each animation frame), merged notices from other threads, and a title that follows the state. An app names each Surface crate with the git URL `https://github.com/chrischeng-c4/surface` and the same `rev` as Weave. With another URL or revision, Cargo builds two copies of Surface, and the types do not match.

A test runs an app with its background threads and no window through `weave_desktop::testing::Harness`. It can also step single frames at chosen times. With a `weave_async::testing::TestClock`, `Harness::advance` lets the time of its timers, loads and writes pass.

The timers, `load` and `write` of `weave-async` run in a desktop app too. Weave brings no HTTP client for the desktop: a future can wait for anything that takes a `Waker`, for example a channel from a thread.

[`examples/desktop`](examples/desktop) opens one window. It runs on macOS only:

```bash
export CARGO_TARGET_DIR=/tmp/cargo-target/weave-main
cargo run -p desktop
```

[ADR 0008](docs/adr/0008-desktop-bridge.md) gives the design and the limits.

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

[`examples/guide`](examples/guide) shows the other features: a layout in a folder, a catch-all route, static files, the 404 page and the error page, a redirect, a query parameter, a component with [its own styles](#component-styles), a session, the metadata, sitemap and `robots.txt` of the [SEO](#seo) section, and the content security policy of the [Security](#security) section. [`examples/todos`](examples/todos) shows a form that works without JavaScript, enhances without a full reload when JavaScript is on, and exposes `#[server]` functions. [`examples/approvals`](examples/approvals) shows [loads, writes and timers](#loading-writing-and-timers) with a small API and two accounts. [`examples/console`](examples/console) shows [soft navigation](#soft-navigation) with a shell, sessions and an event stream. [`examples/qualify`](examples/qualify) is no app to copy: its pages are what a person and the browser tests check on each browser ([ADR 0029](docs/adr/0029-browser-qualification.md)). [`examples/surface-showcase`](examples/surface-showcase) shows `weave-surface` with Material 3 HTML components, Light-DOM Web Components, `base_path`, `#[server]`, true hydration, `<Show>`, `<For>` and `shared_signal`.

`weave dev` builds the app and runs it. It watches `src/`, `public/`, `Cargo.toml` and `build.rs` of the app.
After a change it builds again, starts the server again, and the browser loads the page again.
If the build fails, the server that runs stays.

- `weave dev --watch <path>` watches one more file or folder. Use it for a crate that the app depends on.
- `weave dev --no-watch` builds and runs one time.

`weave build` only builds, and prints the command that starts the server. With `--static` it also runs the server binary once, to write the pages as files: see [Static sites](#static-sites).

`weave build` puts the browser package into a folder with a hash of its content, `/_weave/<hash>/`, and the server lets browsers keep those files for a year. `weave dev` uses plain names.
With `--release`, `weave build` builds the browser half for size: `opt-level="s"`, `lto="fat"` and `codegen-units=1`. The server build keeps the settings of Cargo. A key that is set in `[profile.release]` of the `Cargo.toml` of your workspace, in `.cargo/config.toml` or in the environment wins. So this, in that `Cargo.toml`, turns the small build off:

```toml
[profile.release]
opt-level = 3
lto = false
codegen-units = 16
```

The rules and the cases that are not supported are in [ADR 0035](docs/adr/0035-wasm-size-and-splitting.md#the-size-settings-of-weave-build---release-issue-224).

With `--release`, `weave build` also makes the WebAssembly file smaller with `wasm-opt` of [binaryen](https://github.com/WebAssembly/binaryen), when it is in `PATH`. `--wasm-opt require` makes it an error when it is not, and `--wasm-opt off` skips it. See [ADR 0017](docs/adr/0017-hashed-browser-package.md).

With `--release`, `weave build` also writes `<file>.br` with Brotli level 11 beside each file of the browser package that becomes smaller, and prints a line `browser file:` with the raw size of the WebAssembly file (after `wasm-opt`) and its size with Brotli level 11. It is the size of the `.wasm` file only, without the JavaScript. Above 300,000 bytes with Brotli it prints a warning, with a link to [the guide about a small browser file](docs/operations/small-browser-file.md). The build still succeeds. A build without `--release` and `weave dev` print no size and write no `.br` files ([ADR 0035](docs/adr/0035-wasm-size-and-splitting.md), [ADR 0039](docs/adr/0039-brotli-files-at-build.md)).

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
- A `bool` attribute is present or absent: `disabled=true` writes `disabled`, `disabled=false` writes nothing. A signal or a closure of `bool` does the same and follows the signal, on the server and in the browser: `disabled=busy`, `hidden=move || !open.get()`.
- The attributes `aria-*`, `data-*`, `contenteditable`, `draggable` and `spellcheck` take the text instead: a `bool` gives `"true"` or `"false"`, also for a signal. A bare `<div data-x>` is `data-x="true"`.
- `<svg>` and `<math>` in an island get their own namespace, and `<foreignObject>` goes back to HTML. `Event::target_value` reads `<input>`, `<textarea>` and `<select>`. The server keeps a line break at the start of the text of `<textarea>` and `<pre>`.
- Reactive control flow and shared island state: `<Show when=... fallback=...>` toggles branches reactively, `<For each=... key=... children=.../>` keeps one item for each key and gives `children` a signal of it (see [lists](#lists)), and `shared_signal(key, init)` shares reactive state across islands on the same page. Islands perform true hydration in place on the server-rendered DOM nodes.

Rules of the routes:

- A `_layout.rs` in a folder wraps the pages of that folder and of the folders below it. The layout of an outer folder wraps the layout of an inner folder.
- `[name].rs` takes one part of the path. `[...name].rs` takes the rest of the path, with at least one part. Read both with `request.param("name")`.
- A page function returns `View`, `PageResult` or `Result<View, E>`. For `Err`, and for a panic in the page function, a layout or an island outside `<Suspense>`, the browser gets the page of `_error.rs` with the status 500. When the error page or the 404 page itself panics in this way, the browser gets the built-in page with the same status. The message goes only to the standard error stream of the server.
- A page sets a response header with `PageResult::from(view).header("cache-control", "no-store")`. Call `header` again for another header. A view, a redirect and the 404 page send the headers. A static file and the error page do not. A redirect cannot set `location` this way.
- `_404.rs` and `_error.rs` are in `src/routes`, not in a folder below it. They have the same `page` function as a route, and the root layout wraps them.
- A file in `public/` is served from the root of the site. A page has priority over a file. When a route with a parameter matches the path and its page returns `PageResult::NotFound`, the server sends the file. The server does not serve a file with a name that starts with `.`.
- A static file and a file of the browser package have an `etag`. The tag comes from the size and the modification time of the file. A request with that tag in `if-none-match` gets the status 304 without a body.
- Write `href=asset("/style.css")` to name a file of `public/` by its content: see [Cached static files](#cached-static-files).
- The server compresses a response with Brotli or gzip when the request accepts it, and sends `vary: accept-encoding`. It does not compress an image, except SVG. A static file of at most 8 MiB is compressed one time, at its first request (not in the development mode), and at most 32 MiB of compressed files stay in memory ([ADR 0036](docs/adr/0036-compress-static-files-once.md)). For a file of the browser package, the server reads and verifies a `.br` file written by `weave build --release` instead of compressing ([ADR 0039](docs/adr/0039-brotli-files-at-build.md)). Turn it off with `App::compression(false)`, for example when a proxy in front of the server compresses.
- Add your own axum routes with `App::api(router)`, for [a small backend](#a-small-backend), or with `App::merge(router)`, without the rules of Weave. The compression applies to them. It does not apply to a route that you add after `App::into_router`.
- Serve an app behind a subpath reverse proxy with `App::base_path("/prefix")` (routes stay at `/` while asset URLs, redirects, `<meta name="weave-base-path">`, `#[server]` calls and `request.href(...)` include the prefix), or use `App::base_path_nested("/prefix")` to nest the axum router under `/prefix` directly for local testing.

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
- These replace an element of the same kind: `<title>`, `<base>`, `<meta charset>`, `<meta>` with the same `name`, `property` or `http-equiv`, `<link rel="canonical">`, and `<link rel="alternate">` with the same `hreflang`, `type` and `media`. The page wins over a layout, and an inner layout wins over an outer layout. All other elements are added.
- `<meta name="theme-color">` can be there one time for each `media`, for example one for the light and one for the dark scheme. Write them together, in one `Head` or in the `<head>` of the layout: the `theme-color` elements of a later `Head` (the page, an inner layout) take the place of all the earlier ones.
- `<html>` inside `Head` gives its attributes to the `<html>` element of the document.
- The text of a `<script>` is not escaped, so JSON-LD keeps its quotes. The renderer writes `</` as `<\/`, so the text cannot close the script.

The server reads these environment variables:

| Variable | Default | Meaning |
|---|---|---|
| `WEAVE_ADDR` | `127.0.0.1:3000` | The address of the server |
| `WEAVE_PKG_DIR` | `pkg` | The folder with the browser package. `weave build` prints it. Deploy the whole folder. |
| `WEAVE_PUBLIC_DIR` | `public` | The folder with the static files. `weave dev` sets it to the `public` folder of the app. |
| `WEAVE_STATIC_DIR` | not set | `weave build --static` sets it. `weave::serve` then writes the static files into this folder and returns, and does not listen. Do not set it for a server. |
| `WEAVE_DEV_BUILD` | not set | `weave dev` sets it. Every page then gets the script that loads the page again after a build. Do not set it in production. |

## Before an island is ready

The server sends the HTML of an island. The browser can draw it before the WebAssembly has loaded and the island has taken over. In that time:

- An `on:click` handler does not run for a click, and Weave does not run it later. The browser still does its own action of the element: it submits a form, follows a link or checks a checkbox.
- Text in a field and a choice in a `<select>` stay in the page, but the `on:input` and `on:change` handlers did not run for them.
- Links and POST forms work, also a form that Weave [enhances](#forms-and-data). The island takes over the content that the answer brought.

If the WebAssembly does not load, the page stays in this state. So use a link or a form for an important action. When a button can only work in the island, the server can send it as `disabled`, and `on:mount` enables it:

```rust
let (ready, set_ready) = signal(false);
view! {
    <button
        disabled=move || !ready.get()
        on:mount=move |_| set_ready.set(true)
        on:click=move |_| set_count.update(|count| *count += 1)
    >
        "Add"
    </button>
}
```

Without JavaScript this button stays disabled.

An `on:mount` hook runs after the island has its event listeners. A browser test waits for a mark that the hook sets, for example `data-hydrated`, before it clicks.

## Lists

In an island, `<For>` keeps one item for each key. `children` gets a signal of the item:

```rust
use weave::{For, ForProps, ReadSignal};

#[derive(Clone, PartialEq)]
struct Task {
    id: u32,
    title: String,
    status: String,
}

view! {
    <ul>
        <For
            each=move || tasks.get()
            key=|task: &Task| task.id
            children=|task: ReadSignal<Task>| view! {
                <li>
                    <input value=move || task.with(|task| task.title.clone())/>
                    <span>{move || task.with(|task| task.status.clone())}</span>
                </li>
            }
        />
    </ul>
}
```

When `tasks` changes, an item with a new value shows it, and its nodes stay. The focus, the cursor and the typed text stay, also when the list is reordered around the focused item. An item that moves and does not have the focus can lose its scroll position.

Up to v0.13.0, an item kept its first value, and an app had to build the whole list again to show a change, for example with a `show()` that switched between two copies of it. That loses the focus and the typed text. Remove it, and read the item through its signal.

- Read the value inside a closure. `let title = task.get().title;` in the body of `children` keeps the first value.
- Each binding of an item runs when any field changes, and writes to the DOM only when its result changes. For an expensive part, use `memo`.
- The signal of an item ends with the item. Code that runs later, such as after an `await` or in a timer, copies what it needs before it waits. A read of the signal of a removed item panics.
- A handler can write the list inside `task.with(…)`: effects run when the outermost `with` ends.
- An item without the focus can lose its scroll position and the text that the user selected in it when it moves. An `<iframe>` in such an item loads again.
- An `<input>` that the user edited keeps the typed text: `value=` sets the attribute, not the property.
- A test without a browser can make a `signal`, pass the read half to the item function, render it, and write to it.

The rules are in [ADR 0024](docs/adr/0024-keyed-list-items.md).

## SEO

Weave gives search engines and share cards what they read. The example is [`examples/guide`](examples/guide).

**The site.** Say where the site is public. Weave never takes that URL from the `host` header of a request.

```rust
use weave::{Robots, Site, Sitemap};

let site = Site::new("https://example.com")
    .expect("the URL is an origin")
    .name("Example")
    .title_template("%s | Example")
    .sitemap(Sitemap::new().static_pages().exclude(&["/search"]))
    .robots(Robots::new().disallow("/search"));

weave::serve(my_app::app().site(site)).await
```

**Metadata of a page.**

```rust
use weave::{Metadata, PageRequest, PageResult, view};

pub async fn page(_request: PageRequest) -> PageResult {
    let page = view! { <h1>"Taipei"</h1> };
    PageResult::from(page).meta(
        Metadata::new("Taipei")
            .description("Where to stay in Taipei.")
            .canonical("/taipei")
            .alternate("en", "/taipei")
            .alternate("zh-Hant", "/zh/taipei")
            .image("/share/taipei.png"),
    )
}
```

- Weave writes the `<title>`, the description, the canonical URL, the language links, the Open Graph tags and the Twitter card into the `<head>`.
- A URL is a path of the site or a complete `http` or `https` URL. Weave completes a path with the URL of the site. Without `App::site`, it does not write a path and says so on the standard error stream.
- The order in the `<head>` is: the layouts, the metadata, the `Head` of the page. So an element that the page writes itself wins.
- `noindex()` and `nofollow()` write the `robots` meta element.
- `locale("zh_TW")` writes `og:locale`, and `locale_alternate(..)` writes each `og:locale:alternate`.
  This is the one exception to "the last element of a kind wins": each language is kept, so a layout and a page can each write one. The same language twice is written once.
- `image_size(width, height)` and `image_alt(..)` write `og:image:width`, `og:image:height` and `og:image:alt`. Weave writes them only with an `image`.
- `escape_json_ld(json)` escapes `<` as `\u003c`. `json_ld` uses it, and an app that builds its own structured data can call it too.
- The 404 page and the error page can return metadata. A redirect and `PageResult::NotFound` ignore it.

**Sitemap.** `/sitemap.xml` lists what you ask for:

- `static_pages()` adds every page whose path has no parameter. Without it, no page is added.
- `entries(function)` adds the URLs that an `async` function returns, as `SitemapEntry` values with `lastmod` and language links. The function runs for each request of the sitemap. If it fails, the status is 500 and the message goes only to the standard error stream.
- `exclude(&[path])` leaves paths out.
- `SitemapIndex` builds an index of sitemap files by hand: `SitemapIndex::new().sitemap(url).sitemap_with_lastmod(url, "2026-01-31")`. Each URL is a complete `http` or `https` URL. Its `IntoResponse` gives `application/xml`.
- Above 50,000 URLs or 50 MB, `/sitemap.xml` is an index, and the URLs are in `/sitemap.xml?page=1` and the pages after it.

**robots.txt.** `Site::robots` serves `/robots.txt`, with a `Sitemap:` line when the site has a sitemap. Without it, `public/robots.txt` is served as it is.

- The rules before `user_agent(..)` are for `*`, every crawler, as before.
- `user_agent("GPTBot")` starts a group for one crawler. The rules after it go to that group, until the next `user_agent(..)`. Use a name of letters, digits, `-`, `_` or `.`. Another name is not written, and its rules are not written either.

**A site that search engines must not list**, for example a test copy: `Site::indexable(false)`.
Every response then has `x-robots-tag: noindex, nofollow`.
`robots.txt` does not forbid the pages: a crawler must read a page to see that it may not list it.
A `noindex` is not access control. Protect a private site with a password.

**Redirects.**

| The page returns | Status | The target |
|---|---|---|
| `PageResult::Redirect(path)` | 303 | A path of this site |
| `PageResult::ExternalRedirect(url)` | 303 | A complete `http` or `https` URL |
| `PageResult::tracking_redirect(url)` | 302 | A complete `http` or `https` URL. The response has `cache-control: no-store` and `x-robots-tag: noindex, nofollow` |

- `.permanent()` makes the status 308. Use it when a page has moved for good. It does not change `tracking_redirect`.
- `tracking_redirect` checks only the form of the URL, not its host. Do not pass text of the request to it: use it for a fixed outbound link.
- `PageResult::noindex()` adds `x-robots-tag: noindex, nofollow` to a result that is not HTML, or a page without `Metadata`.
- A target that breaks the rule gives the error page with the status 500. The value goes to the standard error stream.
- Characters outside ASCII are percent-encoded.

**Breaking changes.**

- `PageResult::Redirect` takes only a path of this site. Before, it took any text. Use `ExternalRedirect` for another site.
- A redirect with `.header("location", …)` is now an error.
- `PageResult` is `#[non_exhaustive]`. A `match` on it needs a `_` arm.

The reasons are in [ADR 0004](docs/adr/0004-seo.md).

## Cached static files

`asset` puts a hash of the content into the name of a file of `public/`, so a browser keeps it without asking again, and a new version has a new name:

```rust
use weave::{View, asset, view};

pub fn layout(page: View) -> View {
    view! {
        <html lang="en">
            <head><link rel="stylesheet" href=asset("/style.css")/></head>
            <body>{page}</body>
        </html>
    }
}
```

The page has `/style.0123456789abcdef.css`. The server sends that name with `cache-control: public, max-age=31536000, immutable`.

- `request.asset("/logo.svg")` gives the same URL as a `String`, for a prop of an island or for JSON.
- The base path is added. A `?` or `#` stays at the end. An external URL or a relative path does not change.
- A name with the hash of another content, for example from a page of the version before, gets the present file with `cache-control: no-cache`.
- A path that is not a file of `public/`, for example a missing file, `/` or a folder, gives the plain URL and one message on standard error. A static export stops.
- In an island, `asset` gives the plain name, on the server and in the browser. Give the island a prop for the hashed URL.
- `weave dev` uses the plain names. Weave does not rewrite a plain `href`, or `url()` and `@import` inside a CSS file.

The rules are in [ADR 0022](docs/adr/0022-hashed-static-files.md).

## An app on the home screen

`web_app` gives an app its name, colors and icons for the home screen of a phone. Weave serves `/manifest.webmanifest` and writes the elements of `<head>`: the manifest, `theme-color` and `apple-touch-icon`.

```rust
use weave::WebApp;

app().web_app(
    WebApp::new("Example Tasks")
        .short_name("Tasks")
        .theme_color("#2456a6")
        .theme_color_dark("#10141c")
        .background_color("#ffffff")
        .icon("/icons/app-192.png")
        .icon("/icons/app-512.png")
        .maskable_icon("/icons/maskable-512.png")
        .apple_touch_icon("/icons/apple-180.png"),
)
```

- The icons are files of `public/`, PNG or SVG. Weave reads their type and size. It needs a PNG of 192 x 192 and one of 512 x 512; `apple_touch_icon` is a PNG of 180 x 180. Weave does not make images.
- A problem, for example a missing file or a wrong size, goes to standard error when the server starts, and the icon is left out. A static export stops.
- The URLs have the base path, and the icons have their hashed names ([Cached static files](#cached-static-files)).
- An element of the same kind in a layout or a page wins. A file `public/manifest.webmanifest` wins too.
- The browser fetches the manifest without cookies: a middleware that asks for a login must let it pass.
- A headless Chrome reads the manifest without an error. No real iPhone or Android phone was tried.

There is no service worker and no offline page. The rules are in [ADR 0025](docs/adr/0025-web-app-manifest.md).

## A new version of the app

An open page keeps the islands of the version that it loaded. With `version`, an island can tell the user that a newer app is there:

```rust
use weave::Version;

app().version(Version::build())
```

```rust
use weave::{Show, View, island, new_version, view};

#[island]
pub fn NewVersion() -> View {
    let new = new_version(); // ReadSignal<bool>
    view! {
        <Show when=move || new.get() fallback=|| ()>
            <p>"A new version is there. " <a href="">"Load it"</a></p>
        </Show>
    }
}
```

- **Weave never loads a page again by itself.** The app decides what to show and when to reload.
- `Version::build()` changes with the program of the server and with the browser package of `weave build`. It does not change with content that the server reads at run time: use `Version::new("2026-12-20.3")` then, with 1 to 64 ASCII letters, digits and `. _ - + :`.
- The page asks `/_weave/version.txt`: every five minutes while it is visible, and when it becomes visible after one minute or more. The signal is `true` after three answers in a row with another version, 30 seconds apart. Errors, redirects and login pages do not count.
- `weave dev` has no version, and a static export writes the file.
- A long roll-out with two versions at the same time can give `true` early. After a rollback it is `true` too.

The example is on the `/search` page of `examples/guide`. A page with an island loads the script and the WebAssembly file, so an island like this one in `_layout.rs` makes every page load them. Put it on the pages that need it.

The rules are in [ADR 0026](docs/adr/0026-new-version-signal.md).

## Component styles

A component can have a stylesheet of its own. A page sends only the styles of what it renders.

```css
/* src/components/card.css */
.card { padding: 1rem }
.card .title { font-weight: 600 }
```

```rust
weave::styles!(style, "card.css"); // beside this source file

#[component]
pub fn Card(title: String, children: View) -> View {
    view! { <section class=style::card><h2 class=style::title>{title}</h2>{children}</section> }
}
```

- `styles!` makes a module with one constant for each class. A class that the file does not have is a compile error. `.card-title` is `style::card_title`.
- `class=` takes a class, a list such as `[style::card, "wide", open.then_some(style::open)]`, or a closure that gives a class. Only a class in an attribute loads its file: text made with `format!` or `to_string()` does not.
- Each class name gets a suffix of hex digits, so two files can use one name. Each selector must have a class of the file; a class inside `:not()` does not count. `@scope` needs a root with such a class. `:global(…)` marks the parts that are not of this component.
- Not separated: the names of `@keyframes`, `@font-face`, `@layer`, `@property`, custom properties and ids. A selector such as `.card h2` also reaches the `h2` of a child component.
- `@import`, `</style`, a relative `url()`, an unknown at-rule and incomplete CSS are compile errors. A `url()` that starts with `/` does not get the base path.
- The page has one `<style>` for each used file, at the end of `<head>`. It works with `Csp`, with `<Suspense>`, with enhanced forms, in islands and in static sites.
- Without JavaScript, a late part of `<Suspense>` is shown without the styles that the first part did not have.
- There is no order between the files of two components: do not give one element classes of two files that set the same property.
- A browser does not keep these styles by themselves. For large styles that all pages use, put a file in `public/` and link it with `asset`.

The rules are in [ADR 0023](docs/adr/0023-component-styles.md). The example is the card in `examples/guide`.

## Static sites

A site whose pages are the same for every visitor can be written as files, for a static file host:

```rust
use weave::StaticSite;

async fn posts() -> Result<Vec<String>, std::io::Error> {
    Ok(vec!["/blog/first".to_owned()])
}

let app = my_app::app().static_site(
    StaticSite::new()
        .entries(posts)
        .exclude(&["/search", "/admin/{id}"]),
);
weave::serve(app).await
```

```bash
weave build --release --static              # into <target>/weave/<app>/site
weave build --release --static --out dist
```

- `weave build --static` builds as usual, then runs the server binary with `WEAVE_STATIC_DIR` set. `weave::serve` then writes the files and returns. An app without `weave::serve` calls `App::export(dir)`.
- Each page route without a parameter is exported, and each path that `entries` returns. A route with a parameter needs an entry or an `exclude`. An `exclude` is a path or the pattern of a route.
- Exclude the pages that need a server: a route with an action, a redirect, a page with cookies, an error status or a `<Suspense>` that fails. Each one is a problem that stops the export, and all problems are listed together.
- The sitemap lists only the pages that were written.
- The output folder is replaced as a whole. The CLI refuses a folder that holds a file that it did not write.
- The output has `index.html` for each page, `404.html`, `sitemap.xml` and `robots.txt` of `App::site`, the files of `public/` (and the files that `asset` names, under their hashed names too), the browser package and `.nojekyll`. `StaticSite::html_files()` writes `about.html` instead of `about/index.html`.
- A content security policy and `noindex` become `<meta>` elements. The host must set the other headers: see [static hosts](docs/operations/README.md#static-hosts).
- Server functions, actions, event streams, sessions and middleware need a server. A page is made once, without cookies, a query or a signed-in user.

The rules are in [ADR 0021](docs/adr/0021-static-site-generation.md). The example is [`examples/guide`](examples/guide): see `src/export.rs`.

## Security

**Headers.** Every response has these headers, also a static file and a route of `App::api` or `App::merge`:

- `x-content-type-options: nosniff`
- `referrer-policy: strict-origin-when-cross-origin`
- `x-frame-options: SAMEORIGIN`

A response that already has one of them keeps its own value. Change them with `App::security`:

```rust
use std::time::Duration;
use weave::{Csp, Security};

let security = Security::new()
    .hsts(Duration::from_secs(31_536_000))
    .csp(Csp::new().source("img-src", "https://images.example.com"));

weave::serve(my_app::app().security(security)).await
```

- `hsts` sends `strict-transport-security`. It is off at the start. Turn it on only when the site has HTTPS: a browser keeps it until the time passes.
- `allow_framing()` lets other sites show the pages in a frame.
- `Security::none()` sends no header, for example when a proxy sets them.

**Content security policy.** It is off at the start. `Csp::new()` is this policy:

```text
default-src 'self'; script-src 'self'; style-src 'self'; style-src-attr 'unsafe-inline';
img-src 'self' data:; object-src 'none'; base-uri 'self'; form-action 'self'; frame-ancestors 'self'
```

- Weave adds the hash of every inline script and `<style>` that a view writes, also the script that loads the islands and the script of `weave dev`. You write no hash and no nonce. The HTML and its header can be cached together.
- A page with islands also gets `'wasm-unsafe-eval'`. So does a page with an enhanced form in an app with islands, because the answer to the form can have one.
- `source(directive, value)` allows one more source. A new directive such as `connect-src` keeps `'self'`.
- `report_only()` blocks nothing. The browser reports what it would block. Start with it on a site that runs.
- Only the pages of weave get the policy, not a static file and not a route of `App::api` or `App::merge`.
- A page that sets `content-security-policy` itself gets no policy of weave. It then has no hash, so its inline scripts need their own rules.
- The check of `source` is only for the form of a value. A value that allows too much, such as `*`, is added.

**Strict style attributes.** `Csp::new().strict_style_attributes()` sends `style-src-attr 'none'`. It is off at the start.

- The `<weave-island>` wrapper then has no `style` attribute. A page that has an island, or an enhanced form that can bring one, or, in an app with islands, `<main data-weave-shell>` ([ADR 0031](docs/adr/0031-soft-navigation.md)), gets `<style>weave-island{display:contents}</style>`, and `style-src` gets its hash.
- Your views must not use a `style` attribute: the browser blocks it, also in an island after hydration. Use a class. In the browser, `element.style` (CSSOM) still works.
- A CSS rule of yours that sets `display` on the wrapper and is stronger than the type selector `weave-island`, for example `main > weave-island` or `.list > *`, now wins.
- Let Weave own the policy. A second `content-security-policy` header, from a reverse proxy, an Axum layer or a host, also applies, and the browser enforces both. Each one must allow the page. To keep `frame-ancestors 'none'` at the proxy, send only `content-security-policy: frame-ancestors 'none'` there. To send it from Weave instead, use `Security::new().allow_framing().csp(Csp::new().source("frame-ancestors", "'none'"))`, which also drops `x-frame-options`.
- A page that sets its own policy still gets none from Weave, and the HTML stays the same. That policy must allow the rule: add `'sha256-HRUlEah+WO24tCq6flniPOhslQ9xIYMWX2jPA0ZVOtI='` to its `style-src`.
- The `weave-surface` components need no `style` attribute, so they work with this setting.

What the policy does not allow, or does not protect:

- The policy trusts every script that a view writes. Do not build the text of a script from the data of a request. Put data in `<script type="application/ld+json">` or in a `data-` attribute.
- A `style` attribute is allowed, unless you turn on strict style attributes.
- An attribute such as `onclick`, a `javascript:` URL, and a `<style>` that changes in an island are blocked.
- Some browsers also block a form that the server sends on to another site. Add that site with `source("form-action", …)`.

**Time limit.** The page functions of a request have 30 seconds together. After that the status is 500.
Change it with `App::timeout`; `None` removes it. The functions of the sitemap have the same limit.
The limit cannot stop code that blocks the thread. It also holds for a route of `App::api` until it answers, and it does not apply to the routes of `App::merge`.

**Put a proxy in front of a public server.** `weave::serve` has no limit for the time that a client takes to send a request, and no rate limit.
A platform such as Cloud Run has such a proxy.

**Breaking changes.**

- Another site can no longer show a page in a frame. Call `allow_framing()` if it must.
- A page function that takes more than 30 seconds now gives the status 500.
- `Rendered` is `#[non_exhaustive]` and has the new fields `scripts` and `styles`.

The reasons are in [ADR 0005](docs/adr/0005-security-headers.md).

## Forms and data

A page can answer a form post, keep state, read and write cookies, and sit behind your own middleware. None of it needs JavaScript.

**A form action.** Put `pub async fn action(request: PageRequest)` beside `page` in a route file. The page and its action share one URL. A form with `method="post"` and no `action` attribute posts to the page that shows it. After a post to another route, the address is that route, with and without the [form script](#forms-and-data).

```rust
pub async fn action(request: PageRequest) -> PageResult {
    let item = request.form("item").unwrap_or_default().trim().to_owned();
    if item.is_empty() {
        // Show the form again. The status 422 tells the browser that the post failed.
        return PageResult::from(form_with_error()).status(422);
    }
    save(&request, item);
    // Redirect after a successful post: a reload does not post again.
    PageResult::Redirect("/".to_owned())
}
```

- `weave build` finds a top-level `pub async fn action` and `pub use … action`. An `action` with `#[cfg]` is an error.
- `request.form(name)` is the first value of a field. `request.form_all(name)` has all of them.
- The body must be `application/x-www-form-urlencoded` or `multipart/form-data` (see **File uploads**). Another type gets 415. A body over `App::body_limit` (1 MiB at the start) gets 413, after the server has read and thrown away the rest, at most 20 times the limit plus 64 KiB. A body that is declared larger than that is not read: the 413 goes out at once ([ADR 0038](docs/adr/0038-refused-request-bodies.md)). A body that takes longer than `App::timeout` gets 408.
- A redirect of an action is always 303, so the browser loads the next page with GET. `.permanent()` does not apply.
- A view of an action has `cache-control: no-store` unless it sets its own value. `PageResult::status(code)` gives a view another status. A code that makes no sense (1xx, 204, 205, 3xx, 600 and more) is an error.
- `PageResult::NotFound` from an action shows the 404 page. It never sends a static file.
- A page without an action answers a POST with 405 and the header `allow`.
- The layouts, the content security policy and the metadata apply to the answer of an action as they do to a page.

**File uploads.** Give the form `enctype="multipart/form-data"`. The action reads a file with `request.file(name)`, or all files of one name with `request.files(name)`.

```rust
pub async fn action(request: PageRequest) -> PageResult {
    let Some(photo) = request.file("photo") else {
        return PageResult::from(form_with_error()).status(422);
    };
    save(photo.bytes());
    PageResult::Redirect("/".to_owned())
}
```

- The name (`file_name()`) and the type (`content_type()`) come from the client. Do not use the name as a path: it can hold `/`, `..` and a TAB (other ASCII control characters are refused), and characters of Unicode such as direction marks. Do not trust the type: check the bytes.
- `form` and `form_all` give only the text fields. A file input that the user left empty gives no file.
- The whole body is in memory and counts against `App::body_limit` (1 MiB at the start). `App::file_limit(bytes)` limits one file (no extra limit at the start). `App::part_limit(parts)` limits the files and fields of one form (1000 at the start). Over a limit gives 413. A body that cannot be read, or a part with a header over 16 KiB, gets 400.
- A urlencoded form has at most 10,000 fields. More give 413.
- Measured for bodies of 1 MiB to 64 MiB: a request uses up to 3.4 times the size of the body in memory, and up to 7 times for a urlencoded body with raw bytes that are not UTF-8. Weave does not limit the requests at a time.
- A body more than about 20 times over `body_limit` gets its 413 at once, and Firefox shows a network error in place of it ([ADR 0038](docs/adr/0038-refused-request-bodies.md)).
- For large files, raise `body_limit` and `App::timeout`. The form script gives up after 60 seconds: for a longer upload, add `data-weave-reload` to the form.
- [ADR 0016](docs/adr/0016-file-uploads.md) gives the rules.

**State.** `app().state(value)` stores one value for each type. `request.state::<T>()` reads it in a page, an action, the 404 page and the error page. The type must be `Clone + Send + Sync + 'static`. Use an `Arc` for a database pool or a list.

**Cookies.** `request.cookie(name)` reads a cookie. `PageResult::cookie(Cookie::new(name, value))` sets one. A cookie is `HttpOnly; Secure; SameSite=Lax; Path=/` at the start. Change that with `.path(..)`, `.max_age(..)`, `.same_site(..)`, `.script_readable()` and `.not_secure()`. `Cookie::remove(name)` removes one: give it the same path. A name or a path that cannot be sent makes the page an error. `SameSite=None` needs `Secure`.
A cookie with `Secure` may not work on a plain HTTP address that is not `localhost`. Safari 27.2 did not keep it on `localhost` or `127.0.0.1` either. This was measured in a session of safaridriver; a normal window was not measured. Use `.not_secure()` on your own machine only.
A cookie of `request.cookie` is not signed or encrypted. Do not trust its value: it comes from the client. For a value that the client must not change, sign it, or use a session.

**Sessions and signed cookies.** Give the app a key, then start a session in an action:

```rust
use serde::{Deserialize, Serialize};
use weave::{PageRequest, PageResult, Sessions, SigningKey};

#[derive(Serialize, Deserialize)]
struct Login {
    user: String,
}

// main.rs
let key = SigningKey::from_env("APP_KEY")?; // base64, at least 32 bytes
let app = my_app::app().sessions(Sessions::new(key));

// the action, after it checked the password
pub async fn action(request: PageRequest) -> Result<PageResult, weave::SessionError> {
    let user = check_password(&request);
    Ok(PageResult::Redirect("/".into()).cookie(request.start_session(&Login { user })?))
}

// a page or a server function
let login: Option<Login> = request.session();
// the action that signs out
PageResult::Redirect("/".into()).cookie(request.end_session())
```

- The session is in the cookie `__Host-session`, signed with HMAC-SHA256. There is no store on the server. It is **not encrypted**: the user can read it, so do not put a secret in it.
- It lives 7 days from its start. Change that with `Sessions::max_age`. It does not slide.
- A wrong signature, an expired session and a value that does not fit the type read as `None`.
- `request.sign(Cookie::new(name, value))` signs a cookie of your own, and `request.signed_cookie(name)` reads it. The signature covers the name, **not the path**.
- Another subdomain can set a cookie without the `__Host-` prefix, so it can give the user an older or another valid value of the same name. A name such as `__Host-cart` prevents this. Such a cookie needs `Secure` and `Path=/`, or `sign` returns an error.
- With several cookies of one name, the first valid one counts.
- A route of `App::api` or `App::merge` and a middleware use the same `Sessions`: `sessions.read::<Login>(&headers)`. A route of `App::api` gets it as `Extension<Sessions>`.
- A page has `cache-control: no-store` when the request carries the session cookie or a signed cookie, or the response sets one, unless the page sets `cache-control` itself. A cookie that is not signed changes nothing.
- **A copy of the cookie works until it expires**, also after the user signs out. To end a session at once, keep an ID in it and look it up.
- A GET must not change data: `SameSite=Lax` sends the cookie with a link from another site. The routes of `App::api` have the check of the origin for the other methods. The routes of `App::merge` have none.
- A server function can read a session but cannot start or end one: use an action.
- `Sessions::not_secure()` is for development on plain HTTP. Chromium and Firefox keep the session on `localhost` without it. Safari 27.2 did not, in a session of safaridriver; a normal window was not measured. `SigningKey::random()` is for tests and development.
- To change the key, see [operations](docs/operations/README.md#the-key-of-the-sessions).

The reasons are in [ADR 0020](docs/adr/0020-sessions-and-signed-cookies.md). The example is `/account` in `examples/guide`.

**Middleware.** `app().middleware(|router| router.layer(..))` wraps the whole router with an axum layer. It covers pages, actions, static files, the routes of `App::api` and `App::merge`, the 404 page and the 405 answer. It runs after the router picked the route, so it cannot change the path. A layer can put a value in the request extensions, and a page reads it with `request.extension::<T>()`. The time limit of a page does not include the middleware.

**Cross-origin posts.** The server checks every post to an action:

1. An `Origin` of `null` is refused.
2. An `Origin` that is the origin of `Site`, or one of `Security::trust_origin(..)`, is allowed.
3. For another `Origin`, the header `Sec-Fetch-Site` decides: `same-origin` is allowed, the rest is refused. Without that header, the host of `Origin` must be the `Host` of the request.
4. Without `Origin`, `Sec-Fetch-Site` must be `same-origin` or `none`.
5. A request with none of the two headers is allowed. It does not come from a browser.
6. A header that cannot be read is refused.

A refused post gets 403 with no reason. The reason goes to the standard error stream. `Security::no_origin_check()` turns the check off. `Security::none()` does not turn it off. The routes of [`App::api`](#a-small-backend) get the same check, and the routes of `App::merge` get none.
Behind a proxy that changes `Host`, call `trust_origin` with the public origin.
This replaces a CSRF token. The limits are in [ADR 0006](docs/adr/0006-forms-and-origin-check.md).

**Breaking changes.**

- A route file with a `pub async fn action` that is not a form action now fails to compile. Rename the function.
- `PageRequest` and `PageResult` have new fields and variants. `PageResult` was `#[non_exhaustive]` already.

The example app is [`examples/todos`](examples/todos): a list that works with JavaScript off, updates without a full page load when JavaScript is on (`App::enhance_forms`), and defines `#[server]` functions called from islands over `POST /_weave/fn/<name>` with JSON and origin checks.

An enhanced form can update a page with islands. Weave unmounts the
islands in the replaced region and mounts the new ones. An island outside
that region keeps its state. If a response introduces the first island,
Weave loads the browser package without resubmitting the form.

**Sending, errors and focus.** While a post is on its way, the form has `aria-busy="true"` and the pressed button `aria-disabled="true"`. When the server cannot be reached, gives no answer within 60 seconds, or answers with another status than 2xx or 422, the typed text stays, the form gets `data-weave-error` (`network` or the status) and fires `weave:error`, and you can send it again. The body of such an answer is not shown, so style `form[data-weave-error]`, or the user sees no message. After an update, the focus goes to the first `aria-invalid="true"` field, else to the first field of the form, or to the heading of another page. The address changes as it does without JavaScript: to the route that the form posted to, or to the one that a redirect led to. A message needs only CSS:

```css
form .offline { display: none; }
form[data-weave-error] .offline { display: block; }
```

A form whose action redirects to another origin needs `data-weave-reload`: `fetch` cannot follow it. So does a form whose action can take longer than 60 seconds.

A form that posts to another Weave app on the same origin, or is redirected there, loads the page of that app as a whole. It needs no attribute: see [two apps on one host](docs/operations/small-browser-file.md#two-apps-on-one-host).

**Opt out of the form script.** A form with `data-weave-reload` posts with a full page load, and the page gets no form script when none of its `<form method="post">` elements is enhanced. To turn it off for the whole app, call `App::enhance_forms(false)`. A page does not have its own switch: give each of its POST forms `data-weave-reload`.

**Links that keep the shell.** Write `<main data-weave-shell="console">` around the content of a page: see [Soft navigation](#soft-navigation). A click on a link between two pages with that name then replaces only `<main>`, so an island and an event stream around it go on. A page with `<Suspense>` shows its fallbacks at once, and each part when it arrives, as on a whole page. `data-weave-reload` on a link, or on an element around it, loads the whole page. A page with that attribute has the script for links, also with `enhance_forms(false)`. [ADR 0031](docs/adr/0031-soft-navigation.md) gives the rules.

## A small backend

> **The built-in backend is for small apps.** For a large or complex product, use a backend of its own, and let Weave call it. The pages and islands are still meant for large consoles.
>
> Move when other teams or clients depend on the API, when it must be deployed, scaled or restarted apart from the pages, when work must survive a restart, run at a time or go on after the answer, when the rules of the business are more code than the pages, or when it needs what Weave leaves out, for example rate limits or OpenAPI.
>
> To move, start the same `Router` in a program of its own, and let the proxy send `/api/` there. The islands do not change. The checks of `App::api` do not move along: the new program checks the origin and the login itself.

`App::api(router)` adds the routes of a normal axum `Router` below `/api/`, and puts the rules of Weave around them:

```rust
use axum::{Extension, Json, Router, http::{HeaderMap, StatusCode}, routing::get};
use weave::Sessions;

async fn create(
    Extension(store): Extension<Store>,       // a value of App::state
    Extension(sessions): Extension<Sessions>, // the one of App::sessions
    headers: HeaderMap,
    Json(new): Json<NewNote>,
) -> Result<Json<Note>, StatusCode> {
    let login: Login = sessions.read(&headers).ok_or(StatusCode::UNAUTHORIZED)?;
    Ok(Json(store.add(&login.user, new)))
}

let routes = Router::new().route("/api/notes", get(list).post(create));
weave::serve(my_app::app().state(store).sessions(sessions).api(routes)).await
```

| You want | Use |
|---|---|
| A form that works without JavaScript, or sets a cookie | [A form action](#forms-and-data) |
| One call from one island, no other caller | A `#[server]` function |
| Paths that also a script, a desktop app or a phone calls; GET; an event stream | `App::api` |
| Routes with rules of their own: a webhook with a signature, another framework, a login of another kind | `App::merge` |

- **A request from another site that could change data gets 403,** and the handler does not run: the check of [the form actions](#forms-and-data), for each method but GET, HEAD and OPTIONS.
- `App::timeout` holds until the handler answers (500), and `App::body_limit` for `Json`, `Bytes`, `String` and `Form` (413, after the rest of the body is read, as for a form). A panic is a 500 without its text. An event stream has no time limit after its start.
- An unknown path below `/api/` gives 404 and a wrong method 405. These errors, the 403, the 413 and the 500 of Weave are JSON: `{"status":404,"message":"…"}`.
- An answer has `cache-control: no-store`, unless the route sets another.
- An answer sets a cookie with `(cookie, Json(value))`, where `cookie` is a `weave::Cookie`, for example of `sessions.start(&login)?`.
- **Each route must check who asks, and a GET must not change data.** A client that is not a browser passes the check of the origin.

[The guide](docs/operations/small-backend.md) has the rules in full, the reasons are in [ADR 0037](docs/adr/0037-small-backend.md), and the example is [`examples/approvals`](examples/approvals).

## Soft navigation

With `<main data-weave-shell="name">`, a click, Back and Forward replace only `<main>`. All around it is the shell. [`examples/console`](examples/console) is an app to copy: a menu and a live feed in the shell, three pages, and a sign-in page with sessions.

**What belongs in the shell**

- What lives longer than one page: the menu, the name of the user, an island with an event stream or a timer. A click leaves it as it is.
- Not what differs from page to page: a title, breadcrumbs, a `class="active"`, a count. Only `aria-current` of the links follows. So put these into `<main>`, and style `a[aria-current="page"]`.
- Not props of a shell island that depend on the page. The island does not start again.
- Stylesheets and scripts, in the `<head>` of the layout. Another set of them, or a `<style>` or a script that runs in `<main>`, loads a whole page. A script in a late part does not run after a click.

**Where to write it.** Put the shell in `_layout.rs`. A layout can take `&PageRequest` as a second argument (`fn(View, &PageRequest) -> View`) to add the base path to links, write `aria-current`, and read the session ([ADR 0040](docs/adr/0040-layout-request.md)), as [`examples/console`](examples/console) does. A layout that needs nothing from the request can stay `fn(View) -> View`.

**Sign-in and users**

- Give the sign-in page a shell name of its own, for example `login`. With one name for both, the answer to the sign-in form can put the console into the sign-in page.
- Send the sign-in page with `cache-control: no-store`, and give its name field `autocomplete="off"`. Without them, Back after a sign-out can show the form with the password or the name that was typed.
- Redirect after a sign-in and a sign-out. The answer to a form without a redirect goes into the old shell, also when it has another name.
- Give the sign-out form `data-weave-reload`. The script sends one form at a time and drops a second one, so a press while a save is on its way would do nothing.
- A tab can stay open while another user signs in to the same browser. An answer without a redirect, such as a 422, then goes into the shell of the user before. So a form names its user in a hidden field, and the action redirects when that is not the user of the session. It also saves nothing then.
- An event stream connects again by itself, with the cookie of that moment. So the island names its user, and the route refuses another one. A `#[server]` call of a shell island does the same: its arguments name the user, and the function refuses another one.
- Check the session in each page, each action, each `#[server]` function and each route of `App::api` and `App::merge`. The shell checks nothing, and a server function and a merged route have no check of their own.
- A stream checks the session when it connects. A sign-out in one tab does not end the stream of another tab, and a session has no store on the server, so a copy of the cookie works until it expires. End a stream on the server if that matters.
- An app with a login of its own, and not `App::sessions`, writes the user on the document, for example `<Head><html data-user=key/></Head>`, with a value that differs for each user and role. Without that, a click can put the content of one user into the shell of another.

**What an app must watch**

- **`weave:after-swap`.** `DOMContentLoaded` and `load` do not fire again. Start your own code again at this event, or listen on `document`.
- **Page views.** Count the first page as you do today, because the event does not fire for it. Count later ones at `weave:after-swap`, and only when the address changed: the event also fires after an enhanced form and for each late part of a page that streams.
- **`beforeunload`.** It runs before each soft navigation too. Use it only to ask the user: a handler that closes a connection closes it while the page stays.
- **`data-weave-reload`.** Put it on a link that must load a whole page, for example one that redirects to another origin, or a `GET` that changes something.
- **Download links.** Give them `download`. Without it, the script asks first and then the browser asks again.
- **Two requests.** A click that ends in a whole page load can reach the server two times. Think of view counts, rate limits and messages that are shown one time.
- **Content security policy.** The policy of Weave allows the script. A policy of a proxy or a middleware must allow it too, with `connect-src 'self'`, and in an app with islands the hash of the loader and `'wasm-unsafe-eval'`. A page that sets its own policy loads as a whole page, and its policy must still allow the script.
- **Focus.** Give each page an `<h1>`: it gets the focus after a navigation, unless the link has a fragment or the page has a field with `aria-invalid` or `autofocus`. Style `main[aria-busy="true"]`, because the browser shows no progress of its own.

For two apps on one host, see [the guide](docs/operations/small-browser-file.md).

The checks by hand in Safari and with a screen reader are [not done yet](docs/operations/soft-navigation-checks.md).

## Streaming

A slow part of a page does not have to hold back the rest. Put it in `<Suspense>`:

```rust
use weave::{PageRequest, Suspense, SuspenseProps, View, view};

async fn reviews() -> Result<View, String> {
    let list = load_reviews().await?;
    Ok(view! { <ul>{list}</ul> })
}

pub async fn page(_request: PageRequest) -> View {
    view! {
        <h1>"Product"</h1>
        <Suspense fallback="Loading the reviews…" content={reviews()} error="No reviews now."/>
    }
}
```

- `content` is a future that gives a view, or a `Result` of a view and an error. The futures of all boundaries run at the same time.
- When all are ready at the first poll, the answer is one document. Otherwise the server sends the page with the fallbacks, then each part when it is ready. A small script moves it into its place. Without JavaScript the content is still there, at the end of the page.
- The status, the headers, cookies, redirects and `Head` come from the page function. A `Head` inside a boundary is not written. Keep the content that search engines need outside.
- An error, a panic or a timeout shows `error`, or a short built-in text. The reason goes to the standard error stream. `App::timeout` counts from the start of the request.
- A late boundary runs in another task than the request. A task-local or a tracing span of `App::middleware` does not reach it: read the value in the page function and move it into the future.
- A boundary that waits has `aria-busy="true"`. There is no live region: add one where a screen reader must announce the content.
- `App::streaming(false)` waits for all parts and sends one document.
- In an island, in the fallback of another boundary, in `<head>`, or in `title`, `textarea`, `script` or `style`, a boundary writes only its fallback.
- In `table`, `tbody`, `tr` or `select` the HTML parser moves a boundary out of the element. Put the boundary around the whole element.
- With `Csp`, weave adds the hashes. An inline `<script>` or `<style>` that only a late part has is blocked, unless the first part has the same text. The server reports it. The styles of [`styles!`](#component-styles) are not inline: a late part adopts them, so they need no hash.
- A reverse proxy that buffers responses holds back the whole page. Turn the buffering off.

The rules are in [ADR 0018](docs/adr/0018-streaming-suspense.md). The example is `/slow` in `examples/guide`.

## Loading, writing and timers

An island gets data with `load` and sends a change with `write`. Weave cancels what nobody needs any more, and never sends a write a second time.

```rust
use std::time::Duration;
use weave::http::{HttpError, Request};
use weave::{Cancel, View, island, load, signal, view, write_each};

async fn tasks(cancel: Cancel) -> Result<Vec<Task>, HttpError> {
    Request::get("/api/tasks").send(&cancel).await?.json()
}

async fn finish(task: Task, cancel: Cancel) -> Result<Task, HttpError> {
    let path = format!("/api/tasks/{}/finish", task.id);
    Request::post(path).send(&cancel).await?.json()
}

#[island]
pub fn Tasks() -> View {
    let (message, set_message) = signal(String::new());
    let list = load(|| Some(()), |(), cancel| tasks(cancel))
        .time_limit(Duration::from_secs(15));
    let finishing = write_each(|task: &Task| task.id, finish)
        .on_done(move |task, result| match result {
            Ok(done) => list.edit(|all| replace(all, done)),
            Err(_) => set_message.set(format!("\"{}\" was not finished.", task.title)),
        });
    // on:click=move |_| { finishing.run(task.clone()); }
    …
}
```

| Function | Use it for | At the end of its scope |
|---|---|---|
| `load(key, fetch)` | Data that the screen shows. It loads when the key changes, and `None` loads nothing. | The request is cancelled. |
| `write(send)` | One change at a time, for example the button of a dialog. | The request goes on, and nobody is told. |
| `write_each(key, send)` | One change for each key at the same time, for example for each item of a list. | The request goes on, and nobody is told. |
| `timeout`, `interval` | A notice that goes away, a clock. `pause` and `resume` hold the timer, `restart` starts it again with the whole time, and `cancel` ends it for good. | It stops. |
| `debounce(after, f)` | A search field. `call(value)` runs `f` when no call follows in time, and `flush` runs it now. `cancel` drops only the value that waits: the handle works on. | The value that waits is dropped. |

**The state** is three signals: `value()`, `error()` and `running()`. A write also has [`progress()`](#files-over-http). A reload keeps the old value, so a list stays on the screen. Another key forgets the value: the text of one item never stands below the title of another. The error is `Failed` with the error of your function, or `TimedOut`. A load has a time limit of 30 seconds, and a write one of 60 seconds. Set another with `time_limit`.

- **On the server nothing loads.** The HTML shows the loading state, and the island starts the load in the browser. For data in the first HTML, load it in the page function and give it to the island.
- `reload()` loads again, and `edit(f)` changes the value in place, for example with the answer of a write. `gather(time)` joins many calls of `reload` into one request. A load tries again only when you give it `retry`.
- `run(input)` gives `false` and sends nothing while the same write runs, so a double click sends one time. `on_done` gets the input and the result: name the thing in the message, because its item can be gone from the list. Make a `write_each` in the island and not in the item.
- `weave::http::Request` sends GET, POST, PUT, PATCH and DELETE with JSON or [files](#files-over-http), puts the base path before a path of the app, and stops when the `Cancel` says so. A `#[server]` function works in a `load` or a `write` too. `Request` does no authentication: add the header yourself.
- **After `TimedOut` or a lost connection, the server may have done the write.** Load again to see.

### Files over HTTP

```rust
use weave::http::{File, HttpError, Multipart, Request};

async fn send_photo(photo: File, cancel: Cancel) -> Result<Saved, HttpError> {
    let form = Multipart::new().text("album", "tea").file("photo", photo);
    Request::post("/api/photos").multipart(form).send(&cancel).await?.json()
}

async fn report(month: String, cancel: Cancel) -> Result<Report, HttpError> {
    let answer = Request::get(format!("/api/reports/{month}")).send(&cancel).await?;
    let kind = answer.header("content-type").unwrap_or_default().to_owned();
    Ok(Report { kind, bytes: answer.into_bytes() })
}
```

- `File::new(file_name, content_type, bytes)` makes a file from bytes. In the browser, `File::from(file)` takes the `web_sys::File` of an `<input type="file">`, and does not read it into the memory of the island. Put that call behind `#[cfg(target_arch = "wasm32")]`: the server build of the island does not have it. `file_name()`, `content_type()` and `size()` work for both.
- The browser writes the `content-type` of a multipart request, with the boundary. One that you set with `header` is not sent.
- `bytes()`, `into_bytes()`, `text()` and `json()` read the answer, and `header(name)` gives a header of it, for example `content-disposition`. From another origin, the server must list that one in `Access-Control-Expose-Headers`.
- The whole answer is in memory. For a large file that needs no header of yours, use a link with `download`.
- **For the progress of an upload,** call `send_with_progress(&cancel)` in place of `send(&cancel)`, and read `progress()` of the write: `Some(Progress { sent, total })` in bytes while the upload runs, and `None` before the first report and after the end. A `write_each` has `progress(&key)`. `sent` can be the total while the server still works on the file. All other rules are those of `send`.
- `send_with_progress` to another origin always makes the browser ask first (a CORS preflight): the server must answer an `OPTIONS` request with a status from 200 to 299 and `Access-Control-Allow-Origin`, also for a form that `send` sends without one.
- `cancel()` and the time limit also stop an upload or a download that is on its way. A write has 60 seconds: set `time_limit` for a large file.
- In a native test, `Response::new(200, bytes).with_header("content-type", "application/pdf")` makes an answer. `call.cancel.report_progress(Progress { sent: 1, total: 2 })` on a call of `testing::Calls` reports a progress.

The rules are in [ADR 0030](docs/adr/0030-files-over-http.md).

### The scope that ends a load

A load belongs to the scope that makes it: the island, an item of `<For>`, or a branch of `show(when, || …, || …)`.

**The children of `<Show>` are built one time and then hidden.** Their scope goes on, and so does a load in them. Use `show(when, || …, || …)`, which builds the branch again and ends its scope, or a slot.

`scope_slot()` makes a scope that a handler can start and end, for example for a dialog. `slot.enter(|| …)` ends the old scope and starts a new one. `slot.clear()` ends it.

### Sign-out and another account

Make all loads, writes and timers of one sign-in in a slot. An effect on the account ends the old session and starts the new one:

```rust
let slot = scope_slot();
let (account, set_account) = signal(None::<Account>);
let (session, set_session) = signal(None::<Session>);

effect(move || {
    let account = account.get();
    set_session.set(None);
    slot.clear();
    if let Some(account) = account {
        set_session.set(slot.enter(|| Session::new(account)));
    }
});
```

- To sign out, write `None` into `account`, also in `on_done` after a 401. Do not call `slot.clear()` there: a `memo` of the view could then read a signal that is gone.
- The loads of the old account are cancelled. A write goes on, and the new account hears nothing of it.
- Build the view of a session again for each session, for example with a `<For>` over it. A `show()` on "signed in" keeps the old view when one account follows another.
- Put the account into the input of each request, and take the login from there. A function that reads "the current login" after an `await` can get the one of the next account. A cookie has the same problem.

### A write whose answer matters

A write goes on after the end of its scope, but its answer is lost. This matters when the server gives the answer only one time. An example is a new API key: the old key stops, and the answer has the new one. When the dialog owns this write and the user closes it first, nobody gets the key.

- Make such a write in the island, not in the dialog. The dialog can then close, and `on_done` still runs.
- This removes only one cause. The answer is also lost when the island ends (another page, a sign-out), at the time limit, and with the connection. So the app must do the rest: warn before the user leaves while `running()` is `true`. After `TimedOut` or a lost connection, say that the old key may not work any more, and offer to make another one.

### Tests

A native test needs no browser and no waiting. `testing::TestClock` moves the time, and `testing::Calls` answers the requests in any order:

```rust
let clock = TestClock::install();
let calls = Calls::<u32, Result<String, HttpError>>::new();
let text = load(move || selected.get(), calls.function());
clock.run_due();
let first = calls.next().unwrap();
select.set(Some(2));
assert!(first.cancel.is_cancelled());
```

In a browser test, `Page::on_path` of `weave-browser-test` holds, fails or answers the requests to a path.

The example is [`examples/approvals`](examples/approvals): a list with a filter, a selected item, a dialog, a notice that waits under the pointer, and two accounts. The rules are in [ADR 0028](docs/adr/0028-loading-and-timers.md).

## Live updates

An island shows new data from the server without a reload with `event_source`:

```rust
use weave::{View, event_source, island, signal, view};

#[island]
pub fn Log(job: u32) -> View {
    let (lines, set_lines) = signal(Vec::<String>::new());
    let feed = event_source(&format!("/api/jobs/{job}/events"))
        .on("message", move |event| set_lines.update(|all| all.push(event.data().to_owned())));
    let state = feed.state();
    view! {
        <p>{move || format!("{:?}", state.get())}</p>
        <pre>{move || lines.get().join("\n")}</pre>
    }
}
```

The server side is an axum route that returns `axum::response::sse::Sse`. Add it with [`App::api`](#a-small-backend), or with `App::merge`.

- The island needs no `cfg`. On the server `event_source` opens nothing, and the state is `Connecting`.
- A path with one leading `/` gets the base path.
- `on(name, handler)` gets every event of that name, `message` for events without one. `event.data()`, `event.id()` and `event.json::<T>()` read it.
- The state is `Connecting`, `Open` or `Closed`. The browser connects again by itself after a broken connection, and sends `Last-Event-ID`. After an error status, 204 or another content type it gives up: the state is `Closed`, and `reopen()` connects again.
- A new connection of `reopen()` has no `Last-Event-ID`. Put the last `event.id()` in the URL of a new source, or let the server send the current state first.
- The connection closes when the island is unmounted. `close()` closes it earlier.
- A page that the browser keeps for the back button closes its connections, and opens new ones when it comes back. These have no `Last-Event-ID`.
- An app that serves itself with a graceful shutdown must end its event streams when the shutdown starts, or the shutdown waits for them.
- The route must check who asks. Send keep-alive comments. With HTTP/1.1 a browser has about six connections to one host, so use HTTP/2 at the proxy.
- A proxy that buffers holds the events back, and a platform can limit the time of a request.
- For another origin, allow it with `Csp::new().source("connect-src", …)`.

The rules are in [ADR 0019](docs/adr/0019-server-sent-events.md). The example is `/progress` in `examples/guide`.

## Material 3 HTML (`weave-surface`)

The crate `weave-surface` bridges Surface's `surface-material-html` and `surface-material-tokens` into Weave views. The crate `weave` does not depend on it.
[`examples/surface-showcase`](examples/surface-showcase) serves a script-free feedback form at `/feedback` and an interactive Material 3 console at `/console`.

- `WeaveHost` implements `surface_material_html::Host` with `Slot = View` and `Handler = WeaveHandler`. `to_view` and the component wrappers (`button`, `text_field`, `card`, `checkbox`, `switch`, `radio_group`, `select`, `dialog`, `menu`, `tabs`, `table`, `top_app_bar`, `nav_rail`, `nav_drawer`, `app_scaffold`, `chip`, `badge`, `snackbar`, `banner`) render into `view!` without double escaping.
- With the `ssr` feature, `app().merge(weave_surface::assets_router())` serves the hashed CSS (`/_surface/surface-material.<hash>.css`) and Light-DOM Custom Elements JS (`/_surface/surface-elements.<hash>.js`) with immutable cache headers. Both are the small files of Surface, without comments.
- `<SurfaceStyles base_path=.../>`, `<SurfaceScripts base_path=.../>`, `css_href`, `elements_js_href`, and `theme_style(seed)` wire assets and seed themes into `<Head>` while respecting `App::base_path` and Weave's default `Csp::new()`. Non-`ssr` browser builds omit the axum router and static CSS/JS strings.

**A component that follows a signal.** In an island, give a signal or a closure to `live`, and the result to a `live_…` setter. The component changes in place, and the focus stays:

```rust
use weave_surface::{ButtonOptions, TextFieldOptions, button, live, on_event, text_field};

let (note, set_note) = signal(String::new());

let field = text_field(
    TextFieldOptions::new("note", "note", "Note")
        .live_value(live(note))
        .live_error(live(move || note.with(|note| {
            (note.chars().count() > 60).then(|| "The note is too long.".to_owned())
        })))
        .on_input(on_event(move |event| {
            if let Some(text) = event.target_value() {
                set_note.set(text);
            }
        })),
);
let save = button(
    ButtonOptions::new("save", "Save", action)
        .live_disabled(live(move || note.with(|note| note.chars().count() > 60))),
);
```

| Component | Live options |
|---|---|
| `button`, `baseline_button` | `live_disabled` |
| `text_field` | `live_value`, `live_disabled`, `live_error`, `live_supporting_text` |
| `checkbox`, `switch`, `radio` | `live_checked`, `live_disabled` |
| `select` | `live_disabled`, `live_error` |
| `chip` | `live_selected`, `live_disabled` |
| `dialog`, `nav_drawer`, `bottom_sheet`, `side_sheet` | `live_open` |
| `progress_indicator` | `live_value` |
| `live_tabs(options, live(active))` in place of `tabs` | the index of the active tab |

- The last change wins, also one of the user. Listen to `on_input`, `on_change` and `on_close`, and write the signal there. `Event::target_checked` gives the state of a checkbox, and `selected_tab(&event)` the index of a tab.
- A text that the user typed before the island started stays. The island gets it through `on_input`.
- A dialog or a modal sheet that a signal opens locks the page and makes it dark. `show()` of the element keeps the page free. This is new for a page that writes `open` itself.
- A button that is disabled while it has the focus loses it.
- `nav_drawer` has no `on_close` yet. When the user closes a modal drawer, its signal does not hear it.

The rules are in [ADR 0032](docs/adr/0032-signals-in-surface-components.md).

## Firebase

The crate `weave-firebase` adds Google Analytics, Firebase App Check and the check of Firebase Auth ID tokens to an app. The crate `weave` does not depend on it.
The example is [`examples/firebase`](examples/firebase).

Add `weave-firebase` to the dependencies of the app, and `weave-firebase/ssr` to its feature `ssr`. Copy both from the `Cargo.toml` of the example.

**The script.** Build `Firebase` from the configuration of your web app, and put its script in the root layout:

```rust
use weave_firebase::{Analytics, AppCheckProvider, Consent, Firebase, FirebaseConfig};

let firebase = Firebase::new(FirebaseConfig {
    api_key, project_id, app_id,
    measurement_id: Some(measurement_id),
    ..FirebaseConfig::default()
})
.analytics(Analytics::new().consent(Consent::Denied))
.app_check(AppCheckProvider::RecaptchaEnterprise(site_key));

view! { <body><main>{page}</main>{firebase.script()}</body> }
```

- The script loads the Firebase SDK from `www.gstatic.com` and starts the products that are on.
- Analytics sends one page view for each page load.
- With `Consent::Denied`, Analytics stores nothing until the page calls `window.__weaveFirebase.consent(true)`.
- The values of `FirebaseConfig` are public. The browser gets them. They are not secrets.

**App Check on the server.** App Check protects routes of an API. It does not protect pages: the browser cannot send a header when it opens a page.

```rust
use axum::{Extension, Router, routing::get};
use weave_firebase::{AppCheck, AppCheckClaims};

async fn ping(Extension(claims): Extension<AppCheckClaims>) -> String {
    format!("pong, app {}", claims.app_id)
}

let app_check = AppCheck::new(project_number)?;
let api = Router::new().route("/api/ping", get(ping));
let app = app().merge(app_check.protect(api));
```

- A request without a valid token in the header `x-firebase-appcheck` gets the status 401, with no reason. The reason goes to the standard error stream.
- `AppCheck::new` takes the project number, not the project ID.
- The server gets the public keys of App Check from Google and keeps them for 6 hours. When the keys are old, a token waits at most 2 seconds for the new ones, as for Firebase Auth below. When Google cannot be reached, a known key stays usable until 24 hours after it came. Then each token is refused.
- `AppCheck::allow_apps` accepts only the app IDs that you name.

**Firebase Auth on the server.** `FirebaseAuth` checks Firebase Auth ID tokens in the header `Authorization: Bearer <token>`:

```rust
use axum::{Extension, Router, routing::get};
use weave_firebase::{FirebaseAuth, FirebaseAuthClaims};

async fn me(Extension(claims): Extension<FirebaseAuthClaims>) -> String {
    claims.uid
}

// `emulator` is true only in the configuration of development.
let auth = FirebaseAuth::new(project_id)?.emulator(emulator)?.allow_uids(["uid-alice"]);
let api = Router::new().route("/api/me", get(me));
let app = app().merge(auth.protect(api));
```

- A missing or bad token gets the status 401, and a user ID outside `allow_uids` gets 403, both with an empty body. The reason goes to the standard error stream, without the token.
- Without `allow_uids`, each user of the project is accepted, also an anonymous user and a user of a tenant.
- Do not give access by `email` alone: check `email_verified` too.
- `protect` covers the routes that the router has at that time. A `.fallback()` of the router, and a route that you add after `protect`, are **not** protected.
- **A revoked token is accepted until it expires**, at most one hour and 60 seconds. This is also so for a disabled or deleted user.
- The server keeps the public keys of Google for the time that `Cache-Control` gives, from 5 minutes to 6 hours. When Google cannot be reached, a known key stays usable until 24 hours after it came. When the keys are old, a token waits for the new ones, at most until 2 seconds after the request for them started. When they come in that time, a key that Google removed is refused. Else the old keys are used. Without any usable key the token is refused, and the server tries again after 1 second, then less often, up to once a minute.
- On a platform that limits the CPU after a response (for example Cloud Run with request-based billing), a request for the keys that takes more than 2 seconds can stay unfinished, and the old keys stay in use up to their limit. Keep the CPU on when this matters.
- `emulator(true)` accepts the unsigned tokens of the Auth emulator, so a client can then be any user. It returns an error unless the project ID starts with `demo-`, and when a variable of Cloud Run or App Engine is set. The server says on standard error that the mode is on.
- **These guards know only Cloud Run and App Engine.** On another host (a virtual machine, Kubernetes and so on), a server with a `demo-` ID and `emulator(true)` lets anybody be any user. Turn it on only in the configuration of development.
- Sign-in in the browser and session cookies are not part of the crate.

The reasons are in [ADR 0015](docs/adr/0015-firebase-auth.md).

**App Check in an island.**

```rust
use weave_firebase::{get_with_app_check, spawn_local};

spawn_local(async move {
    match get_with_app_check("/api/ping").await {
        Ok(reply) => set_result.set(format!("{}: {}", reply.status, reply.body)),
        Err(error) => set_result.set(error.to_string()),
    }
});
```

`app_check_token` gives only the token. Send it in the header `weave_firebase::HEADER`, never in a URL.

**The debug provider.** On your own machine reCAPTCHA does not accept `localhost`. Call `Firebase::app_check_debug(true)`.
The browser then writes a debug token to its console. Register that token in the Firebase console.
The token is a secret. Do not put it in the repository. Do not turn the debug provider on in production.

**Content security policy.** Weave adds the hash of the script. An app with a [policy](#security) must also allow these hosts:

| Directive | Hosts |
|---|---|
| `script-src` | `https://www.gstatic.com/firebasejs/`, `https://www.googletagmanager.com`, `https://www.google.com/recaptcha/`, `https://www.gstatic.com/recaptcha/` |
| `connect-src` | `https://firebase.googleapis.com`, `https://firebaseinstallations.googleapis.com`, `https://content-firebaseappcheck.googleapis.com`, `https://*.google-analytics.com`, `https://www.googletagmanager.com` |
| `img-src` | `https://*.google-analytics.com`, `https://www.googletagmanager.com` |
| `frame-src` | `https://www.google.com/recaptcha/`, `https://recaptcha.google.com/recaptcha/` |

Add each host with `Csp::source`, for example `Csp::new().source("script-src", "https://www.googletagmanager.com")`.

The list is from the documents of Firebase and reCAPTCHA on 2026-12-09. The `img-src` row was added later and is not checked against them.
No test runs Firebase under a policy: that needs a Firebase project. Try it with `Csp::report_only` first.

The reasons are in [ADR 0003](docs/adr/0003-firebase-crate.md).

## Not in the MVP

- Streaming in the order of the document. `<Suspense>` streams a part when it is ready ([ADR 0018](docs/adr/0018-streaming-suspense.md))
- Unmount from the generated start function. The generated start function handles form swaps. For manual control, an app can call `mount_islands_with_handles` and `Mounted::unmount` itself ([ADR 0007](docs/adr/0007-island-mount-hook.md)).
- Hot module replacement. `weave dev` loads the whole page again, so the state of the islands is lost.
- WebSocket, sending data to the server over an event stream, a broadcast helper on the server, and one shared event stream for all tabs ([ADR 0019](docs/adr/0019-server-sent-events.md))
- ISR: making a static page again after a time. Also: making only the pages that changed, redirects as files, configuration files for one host, and a preview server ([ADR 0021](docs/adr/0021-static-site-generation.md))
- A CSS pipeline: a preprocessor, Tailwind or minifying. [Component styles](#component-styles) get only scoped class names ([ADR 0023](docs/adr/0023-component-styles.md))
- A store of sessions on the server, encrypted cookies, sliding expiry and CSRF tokens ([ADR 0020](docs/adr/0020-sessions-and-signed-cookies.md))
- For [requests over HTTP](#files-over-http): the progress of a download, a stream as the body or the answer, a body of plain bytes, and saving an answer as a file ([ADR 0030](docs/adr/0030-files-over-http.md))
- JSON bodies for form actions. For uploads: streaming to the disk or to a store, and a progress bar of a form
- Rewriting `url()` and `@import` inside CSS files to the hashed names, `cache-control` for the plain names, `last-modified`, subresource integrity and minifying ([ADR 0022](docs/adr/0022-hashed-static-files.md))
- Preload hints, and more than one WebAssembly file
- For [loads](#loading-writing-and-timers): a cache or a store for the page, a reload when the page gets the focus or the network comes back, and a load during server rendering ([ADR 0028](docs/adr/0028-loading-and-timers.md))
- For an app on the home screen: a service worker, offline pages, push messages, icons that weave makes, and a manifest in more than one language ([ADR 0025](docs/adr/0025-web-app-manifest.md))
- `weave upgrade` and `weave issue`
- For more than one language: choosing a locale for each request and giving it and its texts to the islands ([ADR 0033](docs/adr/0033-locales.md), accepted, not built)
- For SEO: routes for more than one language, a component for JSON-LD, share images that weave makes, one form of a URL (the `/` at the end, upper case), and a command that checks the pages.
- For [the small backend](#a-small-backend): a database or an ORM, accounts, a queue, scheduled work, work after the answer and OpenAPI. The same routes in a desktop app or in a process of its own are accepted, not built ([ADR 0037](docs/adr/0037-small-backend.md))
- For security: a nonce, a `Csp` value for one page, a limit for the time that a client takes to send a request, rate limits, and a check for the origin of the routes of `App::merge`.
- In `weave-firebase`: replay protection for App Check tokens, App Check for pages, Firebase Auth sign-in, session cookies and revoked tokens, Firestore and Firebase Hosting.

## Documents

- [Architecture](docs/architecture.md)
- [Roadmap](docs/roadmap.md)
- [ADR 0001: SSR with islands](docs/adr/0001-ssr-islands.md)
- [ADR 0002: reload in `weave dev`](docs/adr/0002-dev-reload.md)
- [ADR 0003: Firebase in its own crate](docs/adr/0003-firebase-crate.md)
- [ADR 0004: SEO support](docs/adr/0004-seo.md)
- [ADR 0005: security headers](docs/adr/0005-security-headers.md)
- [ADR 0006: forms and the check of the origin](docs/adr/0006-forms-and-origin-check.md)
- [ADR 0010: subpath hosting with `base_path`](docs/adr/0010-base-path.md)
- [ADR 0011: server functions and progressive form enhancement](docs/adr/0011-server-functions-and-progressive-forms.md)
- [ADR 0012: true hydration, reactive control flow, and shared island state](docs/adr/0012-true-hydration-and-v04-reactivity.md)
- [ADR 0013: Material 3 HTML bridge (`weave-surface`)](docs/adr/0013-weave-surface-bridge.md)
- [ADR 0015: Firebase Auth ID tokens on the server](docs/adr/0015-firebase-auth.md)
- [ADR 0018: streaming SSR with `<Suspense>`](docs/adr/0018-streaming-suspense.md)
- [ADR 0016: file uploads in form actions](docs/adr/0016-file-uploads.md)
- [ADR 0017: hashed browser package and wasm-opt](docs/adr/0017-hashed-browser-package.md)
- [ADR 0019: server-sent events in islands](docs/adr/0019-server-sent-events.md)
- [ADR 0020: signed cookies and sessions](docs/adr/0020-sessions-and-signed-cookies.md)
- [ADR 0021: static site generation](docs/adr/0021-static-site-generation.md)
- [ADR 0022: content hashes and caching for the files of `public/`](docs/adr/0022-hashed-static-files.md)
- [ADR 0023: styles per component](docs/adr/0023-component-styles.md)
- [ADR 0025: web manifest, icons and head elements](docs/adr/0025-web-app-manifest.md)
- [ADR 0026: a signal for a new version of the app](docs/adr/0026-new-version-signal.md)
- [ADR 0028: data loading and timers in islands](docs/adr/0028-loading-and-timers.md)
- [ADR 0030: files over HTTP in islands](docs/adr/0030-files-over-http.md)
- [ADR 0031: soft navigation for links](docs/adr/0031-soft-navigation.md)
- [ADR 0032: signals in Surface components](docs/adr/0032-signals-in-surface-components.md)
- [ADR 0033: one locale for the server and the islands (accepted, not built)](docs/adr/0033-locales.md)
- [ADR 0034: a limit on the browsers of the tests, and their end](docs/adr/0034-browser-limit-and-cleanup.md)
- [ADR 0035: the size of the WebAssembly file, and when to split it](docs/adr/0035-wasm-size-and-splitting.md)
- [ADR 0036: a static file is compressed one time](docs/adr/0036-compress-static-files-once.md)
- [ADR 0037: a small backend, for the web (built) and for desktop apps (accepted, not built)](docs/adr/0037-small-backend.md)
- [ADR 0038: the rest of a body that is too large](docs/adr/0038-refused-request-bodies.md)
- [ADR 0039: `weave build --release` writes Brotli 11 files for the browser package](docs/adr/0039-brotli-files-at-build.md)
- [ADR 0040: a layout can take the request](docs/adr/0040-layout-request.md)
- [Contributing](CONTRIBUTING.md)

## License

MIT. See [LICENSE](LICENSE).
