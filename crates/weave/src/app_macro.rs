//! The `app!` macro.

/// Includes the code that `weave_build::generate()` wrote for this app.
///
/// Call it once, at the root of `src/lib.rs`. It defines:
///
/// - `mod routes` and `fn app() -> weave::App`, for the feature `ssr`;
/// - `mod islands` and the table `ISLANDS`;
/// - the start function for the browser, for the target `wasm32`.
#[macro_export]
macro_rules! app {
    () => {
        include!(concat!(env!("OUT_DIR"), "/weave_app.rs"));
    };
}
