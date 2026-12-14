//! Server wiring for the showcase app.

use weave::App;

use crate::security::security;
use crate::store::ConsoleStore;

/// Builds the showcase app at the site root.
///
/// Uses `App::enhance_forms(false)` so `/feedback` stays strictly zero-JS
/// with zero `<script>` elements, matching `acceptance-page.md`.
pub fn server() -> App {
    crate::app()
        .enhance_forms(false)
        .state(ConsoleStore::default())
        .security(security())
        .merge(weave_surface::assets_router())
}

/// Builds the showcase app nested under `prefix` (for example `"/demo-platform"`)
/// for local `base_path` verification without a reverse proxy.
pub fn server_with_base_path(prefix: &str) -> App {
    server().base_path_nested(prefix)
}
