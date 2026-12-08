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
- `src/routes/_layout.rs` has `pub fn layout(page: View) -> View`. It wraps every page.\n\
- `src/islands/<name>.rs` has `#[island] pub fn Name(arg: T) -> View`. Only islands run in the browser.\n",
    ),
    Topic::new(
        "build",
        "how to build and run an app",
        "# Build and run\n\n\
- `weave build --manifest-path <app>/Cargo.toml [--release] [--locked]` builds the browser package, then the server.\n\
- The browser package is in `<target-dir>/weave/<app>/pkg/`. The server is in `<target-dir>/<profile>/<app>`.\n\
- `weave dev --manifest-path <app>/Cargo.toml` builds, then runs the server. It does not watch the files.\n\
- The server reads `WEAVE_ADDR` (default `127.0.0.1:3000`) and `WEAVE_PKG_DIR` (default `pkg`).\n\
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
