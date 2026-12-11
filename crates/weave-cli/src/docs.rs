//! `weave llm`: the documentation for agents, kept in the binary.

use anyhow::Result;
use cli_std::ToolInfo;
use cli_std::llm::{Format, Topic};

pub(crate) const TOOL: ToolInfo = ToolInfo::new(
    "weave",
    "faberline/weave",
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
- A page function can return `Result<View, E>`. For `Err` and for a panic the browser gets the error page with the status 500, not the message.\n\
- A page sets a response header with `PageResult::from(view).header(\"cache-control\", \"no-store\")`. A second call adds a second header.\n\
- `src/routes/_layout.rs` has `pub fn layout(page: View) -> View`. It wraps every page.\n\
- A `_layout.rs` in a folder below `src/routes` wraps the pages of that folder. The layout of the outer folder wraps it.\n\
- `src/routes/_404.rs` and `src/routes/_error.rs` have the same `page` function as a route. They are the pages for the status 404 and 500.\n\
- `public/<file>` is served as `/<file>`. A page has priority over a file. A page that returns `PageResult::NotFound` gives the file its turn, so a route `/{name}` does not hide the files.\n\
- A static file has an `etag`, and `if-none-match` with that tag gets the status 304.\n\
- The server compresses responses with Brotli or gzip when the request accepts it. `App::compression(false)` turns it off.\n\
- `App::merge(router)` adds your own axum routes. The compression applies to them.\n\
- `<Head>…</Head>` in a page, a layout or a component puts its children into the `<head>` of the root layout. Import `weave::{Head, HeadProps}`. The page wins over a layout for `<title>`, `<meta name|property|http-equiv>`, `<base>` and `<link rel=\"canonical\">`. `<html lang=\"de\"/>` inside `Head` sets the attributes of the `<html>` element.\n\
- `src/islands/<name>.rs` has `#[island] pub fn Name(arg: T) -> View`. Only islands run in the browser.\n",
    ),
    Topic::new(
        "build",
        "how to build and run an app",
        "# Build and run\n\n\
- `weave build --manifest-path <app>/Cargo.toml [--release] [--locked]` builds the browser package, then the server.\n\
- The browser package is in `<target-dir>/weave/<app>/pkg/`. The server is in `<target-dir>/<profile>/<app>`.\n\
- `weave dev --manifest-path <app>/Cargo.toml` builds, then runs the server. It watches `src/`, `public/`, `Cargo.toml` and `build.rs` of the app.\n\
- After a change `weave dev` builds again and starts the server again, and the browser loads the page again. If the build fails, the server that runs stays.\n\
- `weave dev --watch <path>` watches one more path. `weave dev --no-watch` builds and runs one time.\n\
- `weave dev` does not return. Run it in the background, and stop it when the work is done.\n\
- The server reads `WEAVE_ADDR` (default `127.0.0.1:3000`), `WEAVE_PKG_DIR` (default `pkg`) and `WEAVE_PUBLIC_DIR` (default `public`).\n\
- The build needs the Rust target `wasm32-unknown-unknown`.\n",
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
        for topic in TOPICS {
            assert!(render(topic.id(), "json").is_ok());
        }
        assert!(render("nope", "md").is_err());
    }
}
