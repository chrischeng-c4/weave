# Keep the browser file small, and run two apps on one host

This guide is for the person who builds an app with Weave. `weave build` puts all
islands of an app into one WebAssembly file, `<app>_bg.wasm`. A page with one
island downloads the code of all of them.

A page with no island does not download the file at all.

This guide describes Weave 0.23.0 and later. v0.22.0 has no
[small build](#a-small-build) of its own:
[Upgrading to v0.23.0](README.md#upgrading-to-v0230) says what changes.

The numbers in this guide come from
[ADR 0035](../adr/0035-wasm-size-and-splitting.md). They were measured on
2026-12-25 with Rust 1.99.1, wasm-bindgen 0.2.130 and binaryen 133. Most of them
are from the "size profile" of that ADR: `opt-level = "z"` and
`codegen-units = 1`, without LTO. The [small build](#a-small-build) below uses
`"s"` with LTO. So the numbers show the order of size of each effect. Your app gives other numbers, so measure it.

## Measure your file

1. Install the `weave` command and the browser target, if you do not have them.
   Use the same `tag` or `rev` as your `weave` dependency:

   ```sh
   cargo install --git https://github.com/chrischeng-c4/weave --tag v0.27.0 weave-cli --locked
   rustup target add wasm32-unknown-unknown
   ```

2. Install `wasm-opt` of [binaryen](https://github.com/WebAssembly/binaryen) and
   `brotli`, for example with `brew install binaryen brotli`. On Linux, take a
   current release of binaryen: an old one can fail on the file. Without
   `wasm-opt`, `weave build` keeps the file as it is and only warns.
3. In the folder of the app, build it:

   ```sh
   weave build --release --wasm-opt require
   ```

4. The command prints a line `browser package:` with a folder. It also prints a
   line `browser file:`, with the size of the WebAssembly file after `wasm-opt`:
   its raw size, and its size with Brotli level 11, which `weave build --release`
   writes beside the file when it is smaller. Read those two numbers. The line
   has the bytes as plain numbers, so a script can read it too.

   This is the output for `hello`, measured on 2026-12-28 (Rust 1.99.1, wasm-opt 133):

   ```text
   browser file: raw 162089 bytes, brotli level 11 56529 bytes
   ```

   The file is in the hash folder that `weave-manifest.json` of the package folder
   names. To measure it yourself, for example with another gzip or Brotli level,
   use these commands:

   ```sh
   PKG=target/weave/my-app/pkg   # the folder of the line "browser package:"
   HASH=$(sed -n 's/.*"hash":"\([0-9a-f]*\)".*/\1/p' "$PKG/weave-manifest.json")
   FILE="$PKG/$HASH/my_app_bg.wasm"
   wc -c < "$FILE"                   # raw
   gzip -6 -c < "$FILE" | wc -c      # gzip
   brotli -q 11 -c < "$FILE" | wc -c # Brotli, the level of the release build
   ```

   `my-app` is the name of the package in `Cargo.toml`. The file name has `_` in
   place of `-`.

Raw is what the browser compiles, and a compressed size is what it downloads.
The size is of the `.wasm` file only. The JavaScript that loads it is not in the
number. The tables of ADR 0035 are at Brotli level 4. Where this guide says
"level 6", the number is at level 6. For a release build, the server usually
sends the verified `.br` file written at Brotli level 11
([ADR 0039](../adr/0039-brotli-files-at-build.md)). When that file is missing
or fails the check, when the plain file is over 8 MiB, when more than 32 MiB
wait in the cache, or when a middleware changed the answer or marked it with a
cookie, `private` or `no-store`, the `.br` file is not used and the server
compresses as before ([ADR 0036](../adr/0036-compress-static-files-once.md)).

ADR 0035 looks at splitting the file again only when a real app passes
**300,000 bytes with Brotli**. A file of exactly 300,000 bytes is not over it.
A build over that limit prints a warning. Weave does not split the file now.

## What helps, at a glance

| Way | Measured effect | What it costs |
|---|---|---|
| [A small build](#a-small-build), the default from v0.23.0 | -123,412 bytes raw (-33%), -40,278 with Brotli level 6, on one example page | A release build takes a little longer |
| [Fewer or smaller dependencies](#the-cost-of-a-dependency) | up to 791 KB raw for one crate | The app loses the crate |
| [Work on the server](#work-on-the-server) | the code that moves; not measured | A request for each use |
| [APIs of the browser](#apis-of-the-browser-in-place-of-a-crate) | not measured | Code that runs only in the browser |
| [Shared row types](#share-row-types) | about 2.4 KB raw for each type that goes (an estimate) | A rule for your types |
| [Two apps](#two-apps-on-one-host) | each app has only its own screens | No shared state in the browser |

## A small build

From v0.23.0, `weave build --release` builds the browser file for size. You set
nothing. It builds the browser half with these keys of the release profile:

```toml
opt-level = "s"
lto = "fat"
codegen-units = 1
```

It is the `weave` command that does this, not the `weave` dependency of the app.
So install the command again.

- The **server** build gets none of these keys. `weave dev`, and `weave build`
  without `--release`, do not change either.
- With Weave v0.23.0 and Surface v0.23.0, the file of the example
  `surface-showcase` has 207,176 bytes in CI. With Weave v0.22.0 and Surface
  v0.22.0 it had 371,334. Surface v0.23.0 has a part in this: the file holds only
  the icons that the code names.
- The effect of the build settings alone, measured on 2026-12-25 before Surface
  v0.23.0: `surface-showcase` went from 371,092 to 247,680 bytes (-33%), and from
  129,997 to 89,719 with Brotli level 6 (-31%). `hello` went from 266,929 to
  162,083 bytes (-39%).
- A clean release build took 2 seconds longer (34 to 37 seconds for
  `surface-showcase`). After a change of one island it took 5.3 seconds in place
  of 3.6. Both are from one Apple silicon Mac on 2026-12-25.
- In Chromium, an update of a list with 1,000 rows took 14% less script time than
  with the defaults of Cargo
  ([issue 224](https://github.com/chrischeng-c4/weave/issues/224)). With
  `opt-level = "z"` it took 24% more, so Weave does not use `"z"`, although its
  file is smaller.

### A key that you set wins

`weave build` adds a key only when nothing sets it. It looks at
`[profile.release]` of the `Cargo.toml` at the **root of your workspace**, at the
config files of Cargo and at the `CARGO_PROFILE_RELEASE_*` variables. Cargo
ignores a profile in a member of a workspace, and so does Weave.

Each key counts for itself. With only `opt-level = 3`, the browser file still gets
`lto = "fat"` and `codegen-units = 1`. A key that you set in `[profile.release]`
applies to the server too, because Cargo does that.

To turn the small build off, set all three keys to the defaults of Cargo:

```toml
[profile.release]
opt-level = 3
lto = false
codegen-units = 16
```

There is no key for the browser build alone. A value that you set, in a file or in
a variable, reaches both builds.

### If you set `lto` before

With `crate-type = ["cdylib", "rlib"]`, Cargo does not run LTO for the browser
file, and it says nothing. v0.22.0 builds this way. From v0.23.0, `weave build`
builds the library for the browser only as a `cdylib`, so an `lto` that you set
now takes effect.

### When the build fails

- With `-C embed-bitcode=no` or `-C prefer-dynamic` in the rustflags, `weave
  build` leaves LTO out by itself and says so.
- When two dependencies export the same `#[no_mangle]` name, LTO fails. Set
  `lto = false`.
- A build script that reads `OPT_LEVEL` as a number fails with `"s"`. Set
  `opt-level = 3`.

`weave build --release` prints the size of the file: see
[Measure your file](#measure-your-file). Above 300,000 bytes with Brotli it prints a
warning, and the build still succeeds.

## The cost of a dependency

One crate can cost more than many screens. A screen of its own costs about 10 KB
raw. The table is the cost of one crate in an island. Both are from ADR 0035
(2026-12-25), with its size profile. The crate numbers also hold one more small
island.

| Crate, features and what the island calls | Raw | gzip | Brotli level 4 (ADR 0035) |
|---|---|---|---|
| `regex` 1, default features: compile and search | 791 KB | 279 KB | 249 KB |
| `toml` 0.8, default features: read a table and write it | 194 KB | 84 KB | 82 KB |
| `pulldown-cmark` 0.13, `html`: Markdown to HTML | 170 KB | 74 KB | 71 KB |
| `url` 2, default features: parse and join | 169 KB | 72 KB | 73 KB |
| `chrono` 0.4, `alloc`: parse and format a date | 30 KB | 11 KB | 11 KB |
| `rust_decimal` 1, no default features: parse and multiply | 19 KB | 7 KB | 7 KB |
| `semver` 1, default features: parse and print | 9 KB | 3 KB | 3 KB |

So look at your dependencies first. Turn off the default features that you do not
use, and measure again. Keep a crate that only the server needs behind your `ssr`
feature: make it optional, and add it to the list that `ssr` has already:

```toml
[dependencies]
pulldown-cmark = { version = "0.13", optional = true }

[features]
ssr = ["weave/ssr", "dep:tokio", "dep:pulldown-cmark"]
```

## Work on the server

The body of a [`#[server]`](../adr/0011-server-functions-and-progressive-forms.md)
function is compiled only for the server. A crate that only this body uses is not
in the browser file. The island pays one request for each use, and it sends and
reads the types of the function. For example, in `src/api.rs`, with
`pub mod api;` in `src/lib.rs`:

```rust
use weave::{ServerFnError, server};

#[server]
pub async fn preview(markdown: String) -> Result<String, ServerFnError> {
    use pulldown_cmark::{Parser, html};
    let mut text = String::new();
    html::push_html(&mut text, Parser::new(&markdown));
    Ok(text)
}
```

Keep the `use` inside the body, as here. A `use` at the top of the file is also
compiled for the browser.

A page function and the props of an island move work to the server too. When the
server knows a value, send it as text that is ready to show.

## APIs of the browser in place of a crate

The browser can format dates and numbers and can read a URL. Call it through
`js-sys` and `web-sys`, for example `js_sys::Date`,
`js_sys::Intl::NumberFormat` and `web_sys::Url`. These crates are only for the
browser:

```toml
[target.'cfg(target_arch = "wasm32")'.dependencies]
js-sys = "0.3"
web-sys = { version = "0.3", features = ["Url"] }
```

An island also renders on the server, where these crates are not there. Put the
call behind `cfg(target_arch = "wasm32")` and give the server a value too:

```rust
fn host_of(address: &str) -> String {
    #[cfg(target_arch = "wasm32")]
    if let Ok(url) = web_sys::Url::new(address) {
        return url.host();
    }
    address.to_owned()
}
```

The first render in the browser must give the same HTML as the server. So call
such a function after the island has started, for example in an event handler.

## Share row types

The browser reads the props of an island and the answers of server functions from
JSON. It has its own code to read each type. In ADR 0035, with its size profile,
the reader of a `Vec` of rows is about 2.4 KB raw for each row type. Screens that
have the same row type share this code.

- Use one row type for lists with the same fields.
- Put only the fields that the island shows in the type.

## An app that is one large island

Some apps have one island that draws the whole page. A split by screen does
nothing for them. Go through the ways in this order:

1. The [small build](#a-small-build), if the app turned it off.
2. The dependencies.
3. Work on the server, and APIs of the browser.
4. Fewer types in props and answers.
5. Two apps, when two parts share no state in the browser.

## Two apps on one host

A very large product can be more than one Weave app: `/shop` and `/admin`, each
with its own crate, its own `base_path`
([ADR 0010](../adr/0010-base-path.md)) and its own browser package. This needs no
new code in Weave.

It has a price:

- A move between the apps loads a new document. `shared_signal` does not reach
  from one app to the other.
- The browser downloads the base of each app: in ADR 0035, with its size profile,
  an app with one island already has 160 to 230 KB raw.
- Both apps are **one origin**. A script in one app can act on the other, and
  each server gets the cookies of both. Use two hosts when the apps must not
  trust each other.

Put the two app crates, and the server crate if you use one, in one Cargo
workspace:

```toml
# Cargo.toml at the root
[workspace]
resolver = "3"
members = ["shop", "admin", "server"]

[workspace.dependencies]
weave = { git = "https://github.com/chrischeng-c4/weave", tag = "v0.27.0" }
weave-build = { git = "https://github.com/chrischeng-c4/weave", tag = "v0.27.0" }
tokio = { version = "1", features = ["macros", "net", "rt-multi-thread"] }
```

Make each app a normal app crate. Give it its prefix as a constant, and a
function that gives its `App` without a base path:

```rust
// shop/src/lib.rs
weave::app!();

pub const BASE: &str = "/shop";

#[cfg(feature = "ssr")]
pub fn server() -> weave::App {
    app() // and your settings: state, security, …
}
```

```rust
// shop/src/main.rs: the app by itself, also for `weave dev`
#[tokio::main]
async fn main() -> std::io::Result<()> {
    weave::serve(shop::server().base_path_nested(shop::BASE)).await
}
```

Weave does not add the prefix to a link that a view writes as text. So
`<a href="/cart">` in `/shop` leaves the app. Write the addresses of the app so:

- In a page, use `request.href("/cart")`.
- In a layout, use `request.href("/cart")` when the layout takes `&PageRequest` ([ADR 0040](../adr/0040-layout-request.md)), or `href=weave::join_base_path(crate::BASE, "/cart")` when it stays `fn(View) -> View`.
- For a file of `public/`, use `asset("/style.css")`.

Each layout also needs a `<head>` ([ADR 0010](../adr/0010-base-path.md)).

Build each app for itself. `weave build` builds one app each run:

```sh
weave build --release --manifest-path shop/Cargo.toml
weave build --release --manifest-path admin/Cargo.toml
```

The packages are in `target/weave/shop/pkg` and `target/weave/admin/pkg`, or
below `CARGO_TARGET_DIR` when you set it. Copy each whole folder, with its
`weave-manifest.json`, and the `public/` folder of each app. The examples below
expect `/srv/shop/pkg`, `/srv/shop/public` and the same for `admin`.

Then choose one of the two ways to run them.

### In one program

A small server crate depends on both app crates, and on the same `weave` as they
do:

```toml
# server/Cargo.toml
[dependencies]
shop = { path = "../shop" }
admin = { path = "../admin" }
weave = { workspace = true, features = ["ssr"] }
axum = "0.8"
tokio = { workspace = true }
```

Each signing key is base64 of at least 32 bytes. Make one for each app with
`openssl rand -base64 32`, and give them in `SHOP_KEY` and `ADMIN_KEY`
([ADR 0020](../adr/0020-sessions-and-signed-cookies.md)).

```rust
// server/src/main.rs
use weave::{Sessions, SigningKey};

#[tokio::main]
async fn main() -> std::io::Result<()> {
    let shop_key = SigningKey::from_env("SHOP_KEY").map_err(std::io::Error::other)?;
    let admin_key = SigningKey::from_env("ADMIN_KEY").map_err(std::io::Error::other)?;
    let shop = shop::server()
        .base_path_nested(shop::BASE)
        .package_dir("/srv/shop/pkg")
        .public_dir("/srv/shop/public")
        .sessions(Sessions::new(shop_key).name("shop"));
    let admin = admin::server()
        .base_path_nested(admin::BASE)
        .package_dir("/srv/admin/pkg")
        .public_dir("/srv/admin/public")
        .sessions(Sessions::new(admin_key).name("admin"));

    let router = shop.into_router().merge(admin.into_router());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:3000").await?;
    axum::serve(listener, router).await
}
```

- Use `base_path_nested` and `Router::merge`. Do not use `Router::nest`: it has
  no route for `/shop/`, the address of the home page.
- Call `package_dir` and `public_dir` for both apps. `WEAVE_PKG_DIR` and
  `WEAVE_PUBLIC_DIR` hold one folder each, so they cannot serve two apps. With
  the folder of the other app, the package of an app gives status 404.
- A path below neither prefix gets an empty 404 from axum. See
  [the files at the root](#files-at-the-root-of-the-host).
- `weave::serve` is not used here, so `WEAVE_ADDR` and `WEAVE_STATIC_DIR` have
  no effect.
- In development, run each app by itself with `weave dev`. Give the second one
  another address, or it cannot start:
  `WEAVE_ADDR=127.0.0.1:3001 weave dev --manifest-path admin/Cargo.toml`. A move
  to the other app works only through the server crate or a proxy.
- For a public server, put a proxy with TLS in front. It ends TLS, keeps the
  `host` header and limits slow requests. The session cookies need HTTPS.
- Build it with `cargo build --release -p <the server crate>`.

### In two programs behind a proxy

Each app keeps its own `main.rs` with `weave::serve`, and calls `base_path` or
`base_path_nested` there. Give each process its own
`WEAVE_ADDR`, `WEAVE_PKG_DIR` and `WEAVE_PUBLIC_DIR`, and its own session name
and key. The proxy sends each prefix to its program.

What the proxy does with the prefix decides the call:

| The proxy | The app uses | The program then sees |
|---|---|---|
| takes `/shop` away | `.base_path("/shop")` | `/`, `/cart` |
| sends the path as it is | `.base_path_nested("/shop")` | `/shop/`, `/shop/cart` |

- Route `/shop` and all paths below `/shop/`. A proxy that takes the prefix away
  must send `/shop/` as `/`.
- The wrong pair gives a 404 on every page.
- A form post is checked against its origin. Current browsers send
  `sec-fetch-site`, which passes. For other clients, keep the `host` header in
  the proxy, or set [`Site`](../adr/0004-seo.md) or `Security::trust_origin`.

The tests of this repository send requests and form posts through a small front
of their own. No proxy product was run.

## Rules for two apps on one origin

### Sessions and cookies

Each app has the session cookie `__Host-session` with `Path=/` at the start. Two
apps would replace each other's cookie, and `base_path` does not change that.

- Give each app its own name with `Sessions::name`, and its own key. With one
  name and one key, each app **accepts the session of the other**.
- `request.end_session()` in an app without `App::sessions` removes
  `__Host-session`. Another name for both apps avoids this too.
- Give your own cookies other names in each app, or set `.path("/shop")` when you
  set and remove them. A `__Host-` cookie must have `Path=/`, so only its name
  can separate it.
- With `App::sessions`, a request with a signed cookie makes the pages of the app
  `cache-control: no-store`. The session of the other app is such a cookie. So a
  user who is signed in to `/admin` gets no cached pages in `/shop`, unless the
  page sets `cache-control` itself.

### Links and redirects

`request.href` and `PageResult::Redirect` add the prefix of their own app. So in
`/shop`, `Redirect("/admin/".into())` goes to `/shop/admin/`.

- Write a link to the other app as it is: `<a href="/admin/">`.
- Redirect to it with `PageResult::ExternalRedirect` and a complete URL, for
  example `https://example.com/admin/`. Take the origin from your settings, not
  from the request.
- A link from `/shop` to `/admin/` loads a new document.
- When one app is at the root (no `base_path`), its links to the other app are
  inside its own paths. On a page with a
  [shell](../adr/0031-soft-navigation.md), the script then asks for the page,
  sees another frame and loads it: the other app answers **two times**. Put
  `data-weave-reload` on such a link, or on an element around it.

### Forms

A form that posts to the other app, or whose action redirects there, loads the
page of the other app as a new document. Write it as any other form:

```html
<form method="post" action="/admin/save">
```

The action runs one time. This needs Weave v0.26.0 or later. The rules are in
[ADR 0011](../adr/0011-server-functions-and-progressive-forms.md), decision 17.

- After a redirect to the other app, its page is asked for two times. A message
  that it shows one time can be lost.
- When one app is at the root, or its prefix is the start of the other one
  (`/shop` and `/shop/admin`), the body of a post to the inner app is sent two
  times: the inner app refuses the first one, before its middleware and its
  action. `data-weave-reload` on the form avoids that. Use it for a large upload:
  over about 20 times `App::body_limit` of the inner app, Firefox shows a network
  error without it.
- There, the inner app must have Weave v0.26.0 or later too. Put
  `data-weave-reload` on a form that posts to an older one, or to a program that
  is not Weave. Without it, an answer that is not a redirect is put into the page
  of the app at the root.
- A proxy must keep the `referer` header. The inner app reads it to know that the
  form is from another app.
- A page with the referrer policy `no-referrer` cannot post to the other app: the
  browser then sends `origin: null`, and the other app answers 403. It is the same
  without JavaScript.
- Give each app its own base path in Weave. Two apps with the same one, for
  example none, count as one app.

### Files at the root of the host

An app with [`App::site`](../adr/0004-seo.md) and its `sitemap` and `robots`
serves them below its prefix: `/shop/sitemap.xml` and `/shop/robots.txt`.
Crawlers read `robots.txt` only at the root of a host. Serve one yourself, from
the proxy or, in one program, with a route next to the apps. Name a sitemap there
only for an app that has one:

```rust
let robots = "User-agent: *\n\
              Sitemap: https://example.com/shop/sitemap.xml\n\
              Sitemap: https://example.com/admin/sitemap.xml\n";
let router = axum::Router::new()
    .route("/robots.txt", axum::routing::get(move || async move { robots }))
    .merge(shop.into_router())
    .merge(admin.into_router());
```

Write its rules with the prefixes, for example `Disallow: /admin/`. The same
holds for `/favicon.ico` and `/.well-known/`.
