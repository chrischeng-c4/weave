//! Placeholder `PageRequest` for non-`ssr` (browser/hydrate) builds.
//!
//! Shared modules containing `#[server]` functions often write
//! `use weave::PageRequest;` at the top of the file. Providing this uninhabited
//! placeholder keeps those imports compiling under `hydrate` (`wasm32`), while
//! `#[server]` strips the `PageRequest` parameter from the client stub.

/// Server-only request context (unavailable in browser builds).
#[derive(Clone, Debug)]
pub struct PageRequest {
    _private: (),
}
