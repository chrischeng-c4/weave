//! `weave llm`: the documentation for agents, kept in the binary.

use anyhow::Result;
use cli_std::ToolInfo;
use cli_std::llm::{Format, Topic};

pub(crate) const TOOL: ToolInfo = ToolInfo::new(
    "weave",
    "chrischeng-c4/weave",
    env!("WEAVE_TARGET"),
    env!("CARGO_PKG_VERSION"),
    env!("WEAVE_GIT_SHA"),
    env!("WEAVE_BUILT_AT"),
);

const TOPICS: &[Topic] = &[
    Topic::new(
        "app",
        "the files of a weave app and what each one does",
        "# The files of a weave app\n\n\
- `Cargo.toml`: `crate-type = [\"cdylib\", \"rlib\"]`; the features `ssr` (default, `weave/ssr`) and `hydrate` (`weave/hydrate`); the build dependency `weave-build`.\n\
- `build.rs`: calls `weave_build::generate()`.\n\
- `src/lib.rs`: calls `weave::app!();`.\n\
- `src/main.rs`: calls `weave::serve(<app>::app()).await`.\n\
- `src/routes/index.rs` is `/`. `src/routes/about.rs` is `/about`. `src/routes/blog/[slug].rs` is `/blog/{slug}`.\n\
- A route file has `pub async fn page(request: PageRequest) -> View` (or `-> PageResult`).\n\
- `src/routes/docs/[...path].rs` is `/docs/{*path}`: the rest of the path, with at least one part. Read it with `request.param(\"path\")`.\n\
- A page function can return `Result<View, E>`. For `Err`, and for a panic in the page function, a layout or an island outside `<Suspense>`, the browser gets the error page with the status 500. When the error page or the 404 page itself panics in this way, the browser gets the built-in page with the same status. The message does not go to the browser.\n\
- A page sets a response header with `PageResult::from(view).header(\"cache-control\", \"no-store\")`. A second call adds a second header.\n\
- `src/routes/_layout.rs` has `pub fn layout(page: View) -> View`, or `pub fn layout(page: View, request: &PageRequest) -> View` when it needs the request (`request.href`, `request.path`, `request.session`). It wraps every page.\n\
- A `_layout.rs` in a folder below `src/routes` wraps the pages of that folder. The layout of the outer folder wraps it.\n\
- `src/routes/_404.rs` and `src/routes/_error.rs` have the same `page` function as a route. They are the pages for the status 404 and 500.\n\
- `public/<file>` is served as `/<file>`. A page has priority over a file. A page that returns `PageResult::NotFound` gives the file its turn, so a route `/{name}` does not hide the files.\n\
- A static file has an `etag`, and `if-none-match` with that tag gets the status 304.\n\
- `href=asset(\"/style.css\")` (import `weave::asset`) names a file of `public/` with a hash of its content, `/style.<hash>.css`, which the server sends as immutable. `request.asset(path)` gives the URL as a `String`. It adds the base path. In an island and in `weave dev` it gives the plain name. A missing file gives the plain URL and one message.\n\
- `app().web_app(WebApp::new(\"Name\").theme_color(\"#2456a6\").icon(\"/icons/app-192.png\").icon(\"/icons/app-512.png\"))` puts the app on the home screen: Weave serves `/manifest.webmanifest` and writes the manifest link, `theme-color` and `apple-touch-icon` into `<head>`. Also `short_name`, `description`, `theme_color_dark`, `background_color`, `start_url`, `display`, `lang`, `maskable_icon` and `apple_touch_icon`.\n\
- Its icons are PNG or SVG files of `public/`. It needs a PNG of 192 x 192 and one of 512 x 512; `apple_touch_icon` is 180 x 180. Weave makes no images. A problem is printed at the start and the value is left out; a static export stops. An element of a layout or a page, or `public/manifest.webmanifest`, wins. A login middleware must let the manifest pass. There is no service worker and no offline page.\n\
- `app().version(Version::build())` (import `weave::Version`) lets an island know that a newer app is there: `let new = weave::new_version();` is a `ReadSignal<bool>`. The page asks `/_weave/version.txt` while it is visible, and the signal is `true` after three answers in a row with another version. Weave never loads the page again by itself. `build()` changes with the server program and the browser package, not with content that the server reads at run time: use `Version::new(\"2026-12-20.3\")` then. `weave dev` has no version. A login middleware should let the file pass.\n\
- `weave::styles!(style, \"card.css\");` beside a component reads a CSS file next to the source file. `class=style::card` (or `[style::card, \"wide\"]`, or a closure) loads that file into the page, one `<style>` for each used file. A missing class is a compile error. Run `weave llm --topic styles`.\n\
- The server compresses responses with Brotli or gzip when the request accepts it. Static files are compressed once at the first request with level 6, or read from verified Brotli 11 `.br` files of the browser package. `App::compression(false)` turns it off.\n\
- `App::api(router)` adds the axum routes of a small backend below `/api/`, with the check of the origin and the limits of Weave: run `weave llm --topic backend`. `App::merge(router)` adds axum routes without these rules. The compression applies to both.\n\
- `<Head>…</Head>` in a page, a layout or a component puts its children into the `<head>` of the root layout. Import `weave::{Head, HeadProps}`. The page wins over a layout for `<title>`, `<meta name|property|http-equiv>`, `<base>` `<link rel=\"canonical\">` and `<link rel=\"alternate\">` with the same `hreflang`, `type` and `media`. `<meta name=\"theme-color\">` can be there one time for each `media`: write the light and the dark one in one `Head` or in the `<head>` of the layout, because the `theme-color` elements of a later `Head` replace all earlier ones. `<html lang=\"de\"/>` inside `Head` sets the attributes of the `<html>` element.\n\
- `src/islands/<name>.rs` has `#[island] pub fn Name(arg: T) -> View`. Only islands run in the browser.\n\
- `<For each=move || items.get() key=|item: &Item| item.id children=|item: ReadSignal<Item>| view! { … }/>` keeps one item for each key. Import `weave::{For, ForProps, ReadSignal}`. `children` gets a `ReadSignal<Item>` of the item. The item type needs `PartialEq`. Read a field inside a closure, as in `{move || item.with(|item| item.title.clone())}`. A read in the body of `children` is not reactive. An item with a new value under its key shows it, and keeps its focus.\n\
- `<Suspense fallback=\"Loading\" content={load()} error=\"Failed\"/>` in a page or a layout streams a slow part. `load()` is an `async fn` that gives a view or a `Result` of one. Import `weave::{Suspense, SuspenseProps}`. The status, headers and `Head` come from the page function. In an island, in the fallback of another boundary, in `<head>`, or in `title`, `textarea`, `script` or `style`, a boundary writes only its fallback. In `table`, `tbody`, `tr` or `select` the HTML parser moves a boundary out of the element, so put the boundary around the whole element.\n\
- `App::timeout` counts for all boundaries from the start of the request. `App::streaming(false)` sends one document. A proxy that buffers responses blocks streaming.\n\
- A late boundary runs in another task: move task-local values from the page function into the future.\n",
    ),
    Topic::new(
        "styles",
        "styles per component with styles!",
        "# Component styles\n\n\
- `weave::styles!(style, \"card.css\");` in `src/components/card.rs` reads `src/components/card.css`. `pub style` makes the module public.\n\
- The module has one `weave::Class` for each class: `.card-title` is `style::card_title`, `.type` is `style::r#type`. A missing class is a compile error.\n\
- `class=style::card`, `class=[style::card, \"wide\", open.then_some(style::open)]` or `class=move || if open.get() { style::open } else { style::closed }`. Only a class as an attribute value loads its file. `format!` and `to_string()` give the name without the file.\n\
- A page has one `<style data-weave-css>` for each used file at the end of `<head>`. It works with `Csp`, `<Suspense>`, enhanced forms, islands and static sites. Without JavaScript a late part misses the files that the first part did not have.\n\
- Each class gets a suffix, the same on the server and in the browser. Each selector must have a class of the file: `h2 {}` alone is an error, and a class inside `:not()` does not count. `@scope` needs a root with such a class. Use `:global(…)` for a part that is not of this component.\n\
- Not separated: the names of `@keyframes`, `@font-face`, `@layer`, `@property`, custom properties and ids. `.card h2` also reaches the `h2` of a child component.\n\
- Errors: `@import`, `</style`, a relative `url()`, an unknown at-rule, incomplete CSS. A `url()` that starts with `/` does not get the base path.\n\
- No order between two files: do not set one property from classes of two files. No preprocessor, Tailwind or minifying. Large shared styles are better in `public/` with `asset`.\n",
    ),
    Topic::new(
        "events",
        "server-sent events in islands with event_source",
        "# Live updates\n\n\
- In an island: `let feed = event_source(\"/api/events\").on(\"message\", move |event| …);`. Import `weave::event_source`. It needs no `cfg`: on the server it opens nothing.\n\
- `on(name, handler)` gets every event of that name, `message` for events without one. `event.data()`, `event.id()`, `event.json::<T>()`.\n\
- `feed.state()` is a `ReadSignal<SourceState>`: `Connecting`, `Open`, `Closed`. The browser reconnects with `Last-Event-ID` after a broken connection. After an error status, 204 or another content type the state is `Closed`: call `reopen()`. A new connection of `reopen()` has no `Last-Event-ID`.\n\
- The unmount of the island closes the connection. `close()` closes it earlier. A page in the back/forward cache closes it too, and opens a new one (no `Last-Event-ID`) when it comes back. `feed.clone()` is the same connection, for a handler or a button.\n\
- A path with one leading `/` gets the base path.\n\
- Server: a route that returns `axum::response::sse::Sse`, added with `App::api` or `App::merge`. It must check who asks. Send keep-alive comments and an `id`. With HTTP/1.1 a browser has about six connections to one host. A proxy that buffers holds the events back.\n\
- An app that serves itself with a graceful shutdown must end its event streams at shutdown, or the shutdown waits for them.\n\
- Another origin needs `Csp::new().source(\"connect-src\", …)`.\n\
- The example is `/progress` in `examples/guide`.\n",
    ),
    Topic::new(
        "backend",
        "a small backend below /api/* with App::api, and when to use another one",
        "# A small backend\n\n\
**The built-in backend is for small apps.** For a large or complex product, use a backend of its own, and let Weave call it. The pages and islands are still meant for large consoles.\n\n\
- Move when one of these is true: other teams or clients depend on the API; it must be deployed, scaled or restarted apart from the pages; work must survive a restart, run at a time or go on after the answer; the rules of the business are more code than the pages; it needs what Weave leaves out (a database or an ORM, accounts, a queue, scheduled work, OpenAPI, rate limits, WebSocket).\n\
- How to move: start the same `Router` in a program of its own with `axum::serve`, and let the proxy send `/api/` there. The islands do not change. The checks of `App::api` do not move along: the new program checks the origin and the login itself.\n\
- Which way: a form that works without JavaScript or sets a cookie is a form action. One call from one island is a `#[server]` function. Paths that also a script, a desktop app or a phone calls, GET and event streams are `App::api`. Routes with rules of their own, such as a webhook with a signature, are `App::merge`.\n\
- `app().api(Router::new().route(\"/api/notes\", get(list).post(create)))`. The paths are complete. A handler is a normal axum handler. `Json` needs the feature `json` of `axum`.\n\
- A handler gets each value of `App::state` as `Extension<T>` (a clone for each request: use an `Arc` for large data) and the sessions as `Extension<Sessions>`: `sessions.read::<Login>(&headers)`. It sets a cookie with `(cookie, Json(value))`, for example of `sessions.start(&login)?`.\n\
- Each method but GET, HEAD and OPTIONS has the check of the origin of a form action: 403, and the handler does not run. A client that is not a browser passes. So each route must check who asks, and a GET must not change data.\n\
- `App::timeout` holds until the handler answers (500), not for an event stream. `App::body_limit` holds for `Json`, `Bytes`, `String` and `Form` (413). A route changes it with `.layer(DefaultBodyLimit::max(bytes))`. A handler that takes the raw `Body` or `Request` has no limit.\n\
- A panic is a 500 without its text. An unknown path below `/api/` is 404, a wrong method 405. These errors are JSON: `{\"status\":404,\"message\":\"…\"}`. In an island, `error.json::<ServerFnError>()` reads it. Any other error stays as the handler or the extractor made it, but a 413 that is a plain text becomes JSON.\n\
- An answer has `cache-control: no-store`, unless the route sets another. A `.fallback()` of the router is not used.\n\
- The guide is `docs/operations/small-backend.md` in the repository, and the example is `examples/approvals`.\n",
    ),
    Topic::new(
        "build",
        "how to build and run an app",
        "# Build and run\n\n\
- `weave build --manifest-path <app>/Cargo.toml [--release] [--locked] [--wasm-opt auto|off|require]` builds the browser package, then the server.\n\
- The browser package is in `<target-dir>/weave/<app>/pkg/`. The server is in `<target-dir>/<profile>/<app>`.\n\
- `weave build` puts the package into `pkg/<hash>/` and names it in `pkg/weave-manifest.json`. Deploy the whole `pkg/` folder. The files are served as `/_weave/<hash>/<app>.js` with a one-year immutable `cache-control`.\n\
- With `--release`, the browser half is built for size: `opt-level=\"s\"`, `lto=\"fat\"`, `codegen-units=1`. The server build keeps the settings of Cargo. A key that the app sets in `[profile.release]` of the workspace, in `.cargo/config.toml` or in `CARGO_PROFILE_RELEASE_*` wins. To turn it off, set `opt-level = 3`, `lto = false` and `codegen-units = 16`.\n\
- With `--release`, `wasm-opt -Oz` of binaryen makes the `.wasm` file smaller. `auto` (default) skips it when it is missing or fails; `require` makes that an error. `weave build --release` also writes `<file>.br` with Brotli level 11 beside each file of the package that becomes smaller (also with `--wasm-opt off`); the server verifies and serves them directly.\n\
- `weave dev` uses the plain names `/_weave/<app>.js`, has no manifest and does not run `wasm-opt`.\n\
- `weave dev --manifest-path <app>/Cargo.toml` builds, then runs the server. It watches `src/`, `public/`, `Cargo.toml` and `build.rs` of the app.\n\
- After a change `weave dev` builds again and starts the server again, and the browser loads the page again. If the build fails, the server that runs stays.\n\
- `weave dev --watch <path>` watches one more path. `weave dev --no-watch` builds and runs one time.\n\
- `weave dev` does not return. Run it in the background, and stop it when the work is done.\n\
- The server reads `WEAVE_ADDR` (default `127.0.0.1:3000`), `WEAVE_PKG_DIR` (default `pkg`) and `WEAVE_PUBLIC_DIR` (default `public`).\n\
- The build needs the Rust target `wasm32-unknown-unknown`.\n\
- `weave build --static [--out <dir>]` also writes the pages as files for a static host. See the topic `static`.\n",
    ),
    Topic::new(
        "static",
        "static site generation with weave build --static",
        "# Static sites\n\n\
- `weave build --release --static [--out <dir>]` builds, then runs the server binary with `WEAVE_STATIC_DIR` set. `weave::serve` then writes the files and returns. The default output is `<target-dir>/weave/<app>/site`.\n\
- `app().static_site(StaticSite::new().entries(function).exclude(&[\"/search\", \"/admin/{id}\"]))`. `function` is `async fn() -> Result<Vec<String>, E>` with paths such as `/blog/first`. An exclude is a path or a route pattern, and it must match.\n\
- Each page route without a parameter is exported. A route with a parameter needs an entry or an exclude.\n\
- Problems stop the export, all listed together: a route with an action, a status other than 200 (also a redirect), a `set-cookie`, a `<Suspense>` that fails, two sources for one file, a path that is not safe as a file name. Exclude such pages.\n\
- Server functions, actions, event streams, sessions and middleware need a server. A page is made once, without cookies or a query.\n\
- Files: `index.html` for each page (`.html_files()` writes `about.html`), `404.html`, `sitemap.xml`, `robots.txt`, `public/`, `_weave/<hash>/` and `.nojekyll`. A file that a page names with `asset` is also written under its hashed name; a missing one is a problem.\n\
- A policy and `noindex` become `<meta>` elements. The host must set the other security headers and `cache-control`.\n\
- The output folder is replaced as a whole. The CLI refuses a folder that is not empty and has no `.weave-static` mark, or that holds a file that weave did not write. A `CNAME` file goes into `public/`.\n\
- The sitemap lists only what was written. A project site below a path needs `App::base_path`.\n\
- `main` must end after `weave::serve`: the CLI stops it 30 seconds after the last file, and the build fails.\n\
- An app without `weave::serve` calls `App::export(dir)` itself.\n",
    ),
    Topic::new(
        "seo",
        "page metadata, sitemap.xml, robots.txt and redirects",
        "# SEO\n\n\
- `app().site(Site::new(\"https://example.com\").expect(\"an origin\"))` says where the site is public. Weave never takes that URL from a request.\n\
- `Site` has `.name(..)`, `.title_template(\"%s | Example\")`, `.indexable(false)`, `.sitemap(..)` and `.robots(..)`.\n\
- A page returns `PageResult::from(view).meta(Metadata::new(title).description(..).canonical(\"/path\"))`.\n\
- `Metadata` also has `.alternate(language, url)`, `.image(url)`, `.noindex()`, `.nofollow()` and `.title_template(..)`.\n\
- `Metadata` has `.locale(\"zh_TW\")`, `.locale_alternate(..)`, `.image_size(width, height)` and `.image_alt(..)` for Open Graph. The image details need `.image(url)`.\n\
- `escape_json_ld(json)` escapes `<` for a JSON-LD script. `.json_ld(..)` uses it.\n\
- An element that the page writes in `<Head>` wins over the same element of the metadata.\n\
- Without `App::site`, a metadata URL that is a path is not written.\n\
- `Sitemap::new().static_pages().exclude(&[\"/search\"]).entries(function)` serves `/sitemap.xml`. `function` is `async fn() -> Result<Vec<SitemapEntry>, E>`.\n\
- `Robots::new().disallow(\"/search\")` serves `/robots.txt`. Without `.robots(..)`, `public/robots.txt` is served.\n\
- `Robots::new().disallow(..).user_agent(\"GPTBot\").disallow(\"/\")` writes a group for each crawler. The rules before `user_agent` are for `*`.\n\
- `SitemapIndex::new().sitemap(url).sitemap_with_lastmod(url, date)` builds a sitemap index by hand. Its URLs are complete.\n\
- `.indexable(false)` sends `x-robots-tag: noindex, nofollow` with every response. It is not access control.\n\
- `PageResult::Redirect(path)` takes only a path of this site. `PageResult::ExternalRedirect(url)` takes an `http` or `https` URL. Both give 303, and `.permanent()` gives 308.\n\
- `PageResult::tracking_redirect(url)` gives 302 with `cache-control: no-store` and `x-robots-tag: noindex, nofollow`. It checks the form of the URL, not the host, so do not pass text of the request.\n\
- `PageResult::from(view).noindex()` adds `x-robots-tag: noindex, nofollow` to the response.\n\
- The example app is `examples/guide`: see `src/site.rs`.\n",
    ),
    Topic::new(
        "security",
        "security headers, the content security policy and the time limit",
        "# Security\n\n\
- Every response has `x-content-type-options: nosniff`, `referrer-policy: strict-origin-when-cross-origin` and `x-frame-options: SAMEORIGIN`. A response keeps its own value.\n\
- `app().security(Security::new().hsts(max_age).csp(Csp::new()))` adds HSTS and a content security policy. Both are off at the start.\n\
- `Security::new().allow_framing()` lets other sites frame the pages. `Security::none()` sends no header.\n\
- With `Csp`, weave adds the hash of every inline script and `<style>` that a view writes. Do not write a hash or a nonce. Do not build a script from the data of a request.\n\
- `Csp::new().source(\"img-src\", \"https://images.example.com\")` allows one more source. `.report_only()` only reports.\n\
- A `style` attribute is allowed. `Csp::new().strict_style_attributes()` sends `style-src-attr 'none'`: then use classes, not `style` attributes, also in islands. Islands keep their layout.\n\
- A second policy, for example of a proxy, also applies. To keep `frame-ancestors 'none'` there, send only that directive.\n\
- `onclick=\"…\"` and `javascript:` URLs are blocked.\n\
- Only pages get the policy, not static files and not the routes of `App::api` or `App::merge`. A page with its own `content-security-policy` header gets no other.\n\
- The page functions of a request have 30 seconds. `App::timeout(limit)` changes it, and `None` removes it.\n\
- Put a proxy in front of a public server: weave has no limit for slow clients and no rate limit.\n\
- The example app is `examples/guide`: see `src/security.rs`.\n",
    ),
    Topic::new(
        "forms",
        "form actions, app state, cookies, sessions, middleware and the check of the origin",
        "# Forms and data\n\n\
- A route file can have `pub async fn action(request: PageRequest) -> impl Into<PageResult>` beside `page`. It answers the POST of a form to the same URL. A page without it answers a POST with 405.\n\
- `request.form(\"name\")` is the first value of a field. `request.form_all(\"name\")` has all of them.\n\
- The body must be `application/x-www-form-urlencoded` or `multipart/form-data` (else 415). `App::body_limit(bytes)` is 1 MiB at the start (413; the server first reads the rest, at most 20 times the limit plus 64 KiB; a body declared larger gets it at once). A slow body gets 408.\n\
- Upload: `<form method=\"post\" enctype=\"multipart/form-data\">`. `request.file(\"name\")` and `request.files(\"name\")` give `file_name()`, `content_type()` and `bytes()`. `form` gives only text fields.\n\
- The file name and type come from the client: never use the name as a path, and check the bytes.\n\
- The body is held in memory. `App::file_limit(bytes)` limits one file (none at the start), `App::part_limit(parts)` limits files and fields (1000). Over a limit: 413. A body that cannot be read: 400. A request used up to 3.4 times the body in memory when measured, and 7 times for urlencoded raw bytes that are not UTF-8.\n\
- A part header over 16 KiB gets 400. A urlencoded form has at most 10,000 fields (413).\n\
- For large files raise `body_limit` and `App::timeout`. The form script gives up after 60 seconds: add `data-weave-reload` for a longer upload.\n\
- A redirect of an action is always 303. Redirect after a successful post. To show a form with errors, return the view with `PageResult::status(422)`.\n\
- A view of an action has `cache-control: no-store`. `PageResult::NotFound` from an action shows the 404 page, never a file.\n\
- `app().state(value)` and `request.state::<T>()` share a value, for example `Arc<Mutex<..>>` or a pool. The type is `Clone + Send + Sync + 'static`.\n\
- `request.cookie(name)` reads a cookie. `PageResult::cookie(Cookie::new(name, value))` sets one: `HttpOnly; Secure; SameSite=Lax; Path=/`. Use `.not_secure()` on plain HTTP. `Cookie::remove(name)` needs the same path.\n\
- `app().middleware(|router| router.layer(..))` wraps the whole router. A page reads a request extension with `request.extension::<T>()`.\n\
- A post to an action is refused with 403 when it comes from another site: the headers `Origin` and `Sec-Fetch-Site` decide. `Security::trust_origin(\"https://example.com\")` allows one more origin, and `Security::no_origin_check()` turns the check off. Behind a proxy that changes `Host`, call `trust_origin`.\n\
- A cookie of `request.cookie` is not signed: do not trust it.\n\
- Sessions: `app().sessions(Sessions::new(SigningKey::from_env(\"APP_KEY\")?))`. The key is base64, at least 32 bytes. In an action, after the password check: `request.start_session(&value)?` gives the cookie for `PageResult::cookie`. `request.session::<T>()` reads it, `request.end_session()` removes it. A server function can only read.\n\
- `request.sign(cookie)?` and `request.signed_cookie(name)` do the same for a cookie of your own. A route of `App::api` or `App::merge` uses `sessions.read::<T>(&headers)`. The first valid cookie of a name counts. The signature does not cover the path. Another subdomain can set a cookie without `__Host-`, so it can give the user an older or another valid value: name a signed cookie `__Host-…` (with `Secure` and `Path=/`, else `sign` fails).\n\
- The session is signed, not encrypted: no secrets in it. A copy of the cookie works until it expires (7 days, `Sessions::max_age`). `SameSite=Lax`, so a GET must not change data. Weave has no CSRF token and no store on the server.\n\
- A page has `cache-control: no-store` when the request carries the session or a signed cookie, or the response sets one, unless it sets its own. `Sessions::also_accept(old_key)` changes keys.\n\
- An unrelated `pub async fn action` in a route file does not compile: rename it.\n\
- The example app is `examples/todos`.\n",
    ),
    Topic::new(
        "firebase",
        "Google Analytics, Firebase App Check and FirebaseAuth with the crate weave-firebase",
        "# Firebase\n\n\
- Add the crate `weave-firebase`. The feature `ssr` of the app turns on `weave-firebase/ssr`. The crate `weave` does not depend on it.\n\
- `Firebase::new(FirebaseConfig { api_key, project_id, app_id, measurement_id: Some(id), ..Default::default() })` holds the settings. The values are public, not secrets.\n\
- `.analytics(Analytics::new())` turns on Google Analytics. `.consent(Consent::Denied)` stores nothing until the page calls `window.__weaveFirebase.consent(true)`.\n\
- `.app_check(AppCheckProvider::RecaptchaEnterprise(site_key))` turns on App Check in the browser.\n\
- Put `{firebase.script()}` at the end of `<body>` in `src/routes/_layout.rs`. It is one module script that loads the Firebase SDK from `www.gstatic.com`.\n\
- `AppCheck::new(project_number)?.protect(router)` makes each route of an axum router ask for a token in the header `x-firebase-appcheck`. Give the result to `App::merge`.\n\
- A request without a valid token gets the status 401 with no reason. The reason goes to the standard error stream.\n\
- A protected handler reads `Extension<AppCheckClaims>`. `claims.app_id` is the Firebase app ID.\n\
- App Check protects API routes, not pages. A page request cannot carry the header.\n\
- In an island, `get_with_app_check(url).await` sends a `GET` request with the token, and `app_check_token().await` gives the token. Call them inside `weave_firebase::spawn_local(async move { … })` in an event handler.\n\
- `Firebase::app_check_debug(true)` is for your own machine. The browser writes a debug token to its console. Register it in the Firebase console. Do not put it in the repository.\n\
- `FirebaseAuth::new(project_id)?.allow_uids([\"uid-alice\"])` checks Firebase Auth ID tokens in the header `Authorization: Bearer <token>`. `auth.protect(router)` checks each route of an axum router, and the handler reads `Extension<FirebaseAuthClaims>`. `claims.uid` is the user ID. Give the result to `App::merge`.\n\
- `protect` covers only the routes that the router has at that time. A `.fallback()` and a route that you add after `protect` are not protected.\n\
- A missing or bad token gets 401, and a user ID outside `allow_uids` gets 403, both with an empty body. Without `allow_uids`, every user of the project is accepted.\n\
- `FirebaseAuth::emulator(true)?` accepts the unsigned tokens of the Auth emulator. It is for development only. It needs a project ID that starts with `demo-`. Its guards know only Cloud Run and App Engine, so turn it on only in the configuration of development.\n\
- Not done: replay protection, App Check for pages, Firebase Auth sign-in, session cookies and revoked tokens, Firestore and Firebase Hosting.\n\
- The example app is `examples/firebase`. It reads `FIREBASE_API_KEY`, `FIREBASE_PROJECT_ID`, `FIREBASE_APP_ID`, `FIREBASE_MEASUREMENT_ID`, `FIREBASE_PROJECT_NUMBER` and `FIREBASE_RECAPTCHA_KEY`.\n",
    ),
];

pub(crate) fn render(topic: &str, format: &str) -> Result<String> {
    cli_std::llm::render(
        TOOL.project(),
        TOOL.version(),
        TOPICS,
        topic,
        Format::parse(format),
    )
}

#[cfg(test)]
mod tests {
    use super::{TOPICS, render};

    #[test]
    fn every_topic_renders() {
        assert!(render("outline", "md").is_ok_and(|text| text.contains("`build`")));
        assert!(render("firebase", "md").is_ok_and(|text| text.contains("weave-firebase")));
        for topic in TOPICS {
            assert!(render(topic.id(), "json").is_ok());
        }
        assert!(render("nope", "md").is_err());
    }

    /// The words that say when an app needs a backend of its own (ADR 0037).
    #[test]
    fn each_text_about_the_small_backend_starts_with_its_limits() {
        let readme = include_str!("../../../README.md");
        let section = readme
            .split("\n## A small backend\n")
            .nth(1)
            .expect("the section of the README");
        let guide = include_str!("../../../docs/operations/small-backend.md");
        let topic = render("backend", "md").expect("the topic `backend`");
        for text in [section, guide, &topic] {
            let start = text.find("**The built-in backend is for small apps.**");
            assert!(start.is_some_and(|start| start < 200), "{start:?}");
            let near: String = text.chars().take(2500).collect();
            for part in [
                "a backend of its own",
                "still meant for large consoles",
                "deployed, scaled or restarted apart",
                "survive a restart",
                "more code than the pages",
                "rate limits",
                "start the same `Router` in a program of its own",
                "checks the origin and the login itself",
            ] {
                assert!(near.contains(part), "{part}");
            }
            for way in ["form action", "`#[server]`", "`App::api`", "`App::merge`"] {
                assert!(text.to_lowercase().contains(&way.to_lowercase()), "{way}");
            }
        }
        assert!(render("app", "md").is_ok_and(|text| text.contains("App::api(router)")));
    }

    #[test]
    fn firebase_topic_describes_firebase_auth() {
        assert!(render("firebase", "md").is_ok_and(|text| text.contains("FirebaseAuth")));
        assert!(render("firebase", "md").is_ok_and(|text| {
            text.contains("Not done: replay protection, App Check for pages, Firebase Auth sign-in")
        }));
    }

    #[test]
    fn app_topic_lists_where_a_boundary_writes_only_its_fallback() {
        assert!(render("app", "md").is_ok_and(|text| {
            text.contains("in the fallback of another boundary")
                && text.contains("writes only its fallback")
                && text.contains("`title`, `textarea`, `script` or `style`")
        }));
    }

    #[test]
    fn app_topic_says_the_parser_moves_a_boundary_out_of_a_table() {
        assert!(render("app", "md").is_ok_and(|text| {
            text.contains("In `table`, `tbody`, `tr` or `select` the HTML parser moves a boundary out of the element")
                && text.contains("put the boundary around the whole element")
                && !text.contains("between a table and its cells")
        }));
    }

    #[test]
    fn app_topic_describes_the_app_on_the_home_screen() {
        assert!(render("app", "md").is_ok_and(|text| {
            text.contains("app().web_app(")
                && text.contains("/manifest.webmanifest")
                && text.contains("192 x 192")
                && text.contains("512 x 512")
                && text.contains("180 x 180")
                && text.contains("wins")
                && text.contains("no service worker")
        }));
    }

    #[test]
    fn app_topic_describes_the_signal_for_a_new_version() {
        assert!(render("app", "md").is_ok_and(|text| {
            text.contains("app().version(Version::build())")
                && text.contains("Version::new(")
                && text.contains("new_version()")
                && text.contains("/_weave/version.txt")
                && text.contains("three answers in a row")
                && text.contains("never loads the page again")
        }));
    }

    #[test]
    fn app_topic_describes_a_keyed_list_with_a_signal_of_each_item() {
        assert!(render("app", "md").is_ok_and(|text| {
            text.contains("children=|item: ReadSignal<Item>|")
                && text.contains("The item type needs `PartialEq`")
                && text.contains("A read in the body of `children` is not reactive")
        }));
    }
}
