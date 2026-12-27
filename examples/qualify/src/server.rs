//! The app as `main.rs` serves it. The tests use it too.

use axum::Router;
use axum::http::header::CONTENT_TYPE;
use axum::routing::get;
use weave::{App, Csp, Security, Sessions, SigningKey, Version, WebApp};

use crate::{ticks, upload_limit};

/// Where the script of [`Options::version_script`] is served.
pub const VERSION_SCRIPT: &str = "/qualify/clock.js";

/// What can differ between a start by a person and one by a test.
#[derive(Clone, Default)]
pub struct Options {
    /// The version of the app. Without it, the version of the build.
    pub version: Option<String>,
    /// A script for the head of `/version`. Only a test gives one.
    pub version_script: Option<&'static str>,
    /// Sessions without `Secure`. Only a test turns it on: Safari keeps no
    /// `Secure` cookie on plain HTTP in a session of safaridriver.
    pub sessions_not_secure: bool,
}

/// What `/version` shows.
#[derive(Clone)]
pub struct VersionPage {
    pub version: Option<String>,
    pub script: bool,
}

fn web_app() -> WebApp {
    // The icons are a check mark on one color, made for this app.
    WebApp::new("Qualify")
        .short_name("Qualify")
        .description("The pages that are checked on each browser.")
        .theme_color("#0f6b4f")
        .background_color("#ffffff")
        .icon("/icons/app-192.png")
        .icon("/icons/app-512.png")
        .maskable_icon("/icons/maskable-512.png")
        .apple_touch_icon("/icons/apple-180.png")
}

/// The app. The key of its sessions is random, so a restart signs everybody
/// out.
#[must_use]
pub fn server(options: Options) -> App {
    let version = match &options.version {
        Some(text) => Version::new(text),
        None => Version::build(),
    };
    let page = VersionPage {
        version: options.version,
        script: options.version_script.is_some(),
    };
    let mut extra = ticks::routes();
    if let Some(script) = options.version_script {
        extra = extra.merge(Router::new().route(
            VERSION_SCRIPT,
            get(move || async move { ([(CONTENT_TYPE, "text/javascript")], script) }),
        ));
    }
    let mut sessions = Sessions::new(SigningKey::random());
    if options.sessions_not_secure {
        sessions = sessions.not_secure();
    }
    crate::app()
        .security(Security::new().csp(Csp::new().strict_style_attributes()))
        .web_app(web_app())
        .public_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/public"))
        .version(version)
        .sessions(sessions)
        .state(page)
        .body_limit(upload_limit::UPLOAD)
        .middleware(upload_limit::wrap)
        .merge(extra)
}
