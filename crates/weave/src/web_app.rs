//! The name, the colors and the icons of an app on the home screen (ADR 0025).

use std::path::Path;

use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE, ETAG};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use serde_json::{Map, Value, json};
use weave_view::{View, el};

use crate::asset_url::Scope;
use crate::icon::{self, Image};
use crate::{assets, base_path};

/// The name of the web manifest: the last part of its path.
pub(crate) const MANIFEST: &str = "manifest.webmanifest";

/// How the app is shown: the `display` member of the web manifest.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Display {
    /// The whole screen.
    Fullscreen,
    /// Like an app of the system, without the bar of the browser.
    #[default]
    Standalone,
    /// Like an app, with a few buttons of the browser.
    MinimalUi,
    /// A tab of the browser. A browser does not offer to install such an app.
    Browser,
}

impl Display {
    fn name(self) -> &'static str {
        match self {
            Self::Fullscreen => "fullscreen",
            Self::Standalone => "standalone",
            Self::MinimalUi => "minimal-ui",
            Self::Browser => "browser",
        }
    }
}

/// The name, the colors and the icons of an app on the home screen of a phone.
/// Give it to [`crate::App::web_app`].
///
/// A path is a path of this app, without the base path. An icon is a PNG or an
/// SVG file of the folder of the static files. A color is a hex color such as
/// `#2456a6`. A value that is not valid is left out, and the server says so
/// when it starts; a static export stops.
///
/// ```
/// let web_app = weave::WebApp::new("Example Tasks")
///     .short_name("Tasks")
///     .theme_color("#2456a6")
///     .icon("/icons/app-192.png")
///     .icon("/icons/app-512.png");
/// ```
#[derive(Clone)]
pub struct WebApp {
    name: String,
    short_name: Option<String>,
    description: Option<String>,
    theme_color: Option<String>,
    theme_color_dark: Option<String>,
    background_color: Option<String>,
    start_url: String,
    display: Display,
    lang: Option<String>,
    /// The path and the purpose.
    icons: Vec<(String, &'static str)>,
    apple_touch_icon: Option<String>,
}

impl WebApp {
    /// An app with this name, without colors and icons.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            short_name: None,
            description: None,
            theme_color: None,
            theme_color_dark: None,
            background_color: None,
            start_url: "/".to_owned(),
            display: Display::default(),
            lang: None,
            icons: Vec::new(),
            apple_touch_icon: None,
        }
    }

    /// The name below the icon, when the whole name is too long there.
    #[must_use]
    pub fn short_name(mut self, name: impl Into<String>) -> Self {
        self.short_name = Some(name.into());
        self
    }

    /// What the app is for.
    #[must_use]
    pub fn description(mut self, text: impl Into<String>) -> Self {
        self.description = Some(text.into());
        self
    }

    /// The color of the bars around the app. With a dark color too, it is the
    /// color of the light scheme.
    #[must_use]
    pub fn theme_color(mut self, color: impl Into<String>) -> Self {
        self.theme_color = Some(color.into());
        self
    }

    /// The color of the bars in the dark scheme. Only the elements of `<head>`
    /// have it: a web manifest has one color.
    #[must_use]
    pub fn theme_color_dark(mut self, color: impl Into<String>) -> Self {
        self.theme_color_dark = Some(color.into());
        self
    }

    /// The color of the screen while the app starts.
    #[must_use]
    pub fn background_color(mut self, color: impl Into<String>) -> Self {
        self.background_color = Some(color.into());
        self
    }

    /// The page that opens from the home screen. It is `/` at the start.
    #[must_use]
    pub fn start_url(mut self, path: impl Into<String>) -> Self {
        self.start_url = path.into();
        self
    }

    /// How the app is shown. It is [`Display::Standalone`] at the start.
    #[must_use]
    pub fn display(mut self, display: Display) -> Self {
        self.display = display;
        self
    }

    /// The language of the name and the description, for example `en`.
    #[must_use]
    pub fn lang(mut self, language: impl Into<String>) -> Self {
        self.lang = Some(language.into());
        self
    }

    /// Adds an icon. A browser needs a PNG of 192 x 192 and one of 512 x 512.
    /// Call it for each file.
    #[must_use]
    pub fn icon(mut self, path: impl Into<String>) -> Self {
        self.icons.push((path.into(), "any"));
        self
    }

    /// Adds an icon that a system may cut into its own shape. Keep the
    /// important part in the circle with the radius of 40 % of its width.
    #[must_use]
    pub fn maskable_icon(mut self, path: impl Into<String>) -> Self {
        self.icons.push((path.into(), "maskable"));
        self
    }

    /// The icon of the home screen of an iPhone or iPad: a PNG of 180 x 180.
    #[must_use]
    pub fn apple_touch_icon(mut self, path: impl Into<String>) -> Self {
        self.apple_touch_icon = Some(path.into());
        self
    }

    /// Reads the icons of `public_dir` and leaves out what is not valid.
    pub(crate) fn check(&self, public_dir: &Path) -> Checked {
        let mut app = self.clone();
        let mut problems = Vec::new();
        let mut problem = |text: String| problems.push(format!("web app: {text}"));
        if app.name.trim().is_empty() {
            problem("the name is empty".to_owned());
            app.name.clear();
        }
        for (what, color) in [
            ("theme color", &mut app.theme_color),
            ("dark theme color", &mut app.theme_color_dark),
            ("background color", &mut app.background_color),
        ] {
            if let Some(value) = color.take_if(|value| !is_hex_color(value)) {
                problem(format!("the {what} {value:?} is not a hex color"));
            }
        }
        if !is_app_path(&app.start_url) {
            problem(format!(
                "the start URL {:?} is not a path of this app",
                app.start_url
            ));
            "/".clone_into(&mut app.start_url);
        }

        let mut icons = Vec::new();
        for (path, purpose) in std::mem::take(&mut app.icons) {
            let (kind, sizes) = match icon::read(public_dir, &path) {
                Ok(Image::Png { width, height }) if width == height => {
                    ("image/png", format!("{width}x{height}"))
                }
                Ok(Image::Png { width, height }) => {
                    let size = format!("{width} x {height}");
                    problem(format!(
                        "the icon {} is {size}, not square",
                        path.escape_debug()
                    ));
                    continue;
                }
                Ok(Image::Svg) => ("image/svg+xml", "any".to_owned()),
                Err(why) => {
                    problem(format!("the icon {} {why}", path.escape_debug()));
                    continue;
                }
            };
            icons.push(Icon {
                path,
                kind,
                sizes,
                purpose,
            });
        }
        for size in [192, 512] {
            let sizes = format!("{size}x{size}");
            let found = icons.iter().any(|icon| {
                icon.purpose == "any" && icon.kind == "image/png" && icon.sizes == sizes
            });
            if !found {
                problem(format!("no icon is a PNG of {size} x {size}"));
            }
        }
        if let Some(path) = app.apple_touch_icon.take() {
            let why = match icon::read(public_dir, &path) {
                Ok(Image::Png {
                    width: 180,
                    height: 180,
                }) => None,
                Ok(_) => Some("is not a PNG of 180 x 180"),
                Err(why) => Some(why),
            };
            match why {
                None => app.apple_touch_icon = Some(path),
                Some(why) => problem(format!(
                    "the apple-touch-icon {} {why}",
                    path.escape_debug()
                )),
            }
        }
        Checked {
            app,
            icons,
            problems,
        }
    }
}

struct Icon {
    path: String,
    kind: &'static str,
    sizes: String,
    purpose: &'static str,
}

/// A [`WebApp`] whose values are all valid.
pub(crate) struct Checked {
    app: WebApp,
    icons: Vec<Icon>,
    /// One line for each value that was left out or is missing.
    pub(crate) problems: Vec<String>,
}

impl Checked {
    fn manifest(&self, base: &str, assets: &Scope) -> String {
        let app = &self.app;
        let root = format!("{base}/");
        let mut manifest = Map::new();
        let mut member = |name: &str, value: Value| manifest.insert(name.to_owned(), value);
        if !app.name.is_empty() {
            member("name", app.name.clone().into());
        }
        for (name, value) in [
            ("short_name", &app.short_name),
            ("description", &app.description),
            ("lang", &app.lang),
            ("theme_color", &app.theme_color),
            ("background_color", &app.background_color),
        ] {
            if let Some(value) = value {
                member(name, value.clone().into());
            }
        }
        member("id", root.clone().into());
        member("scope", root.into());
        member("start_url", base_path::join(base, &app.start_url).into());
        member("display", app.display.name().into());
        let icons = self.icons.iter().map(|icon| {
            json!({
                "src": assets.url(&icon.path),
                "sizes": icon.sizes,
                "type": icon.kind,
                "purpose": icon.purpose,
            })
        });
        member("icons", icons.collect());
        Value::Object(manifest).to_string()
    }

    /// The answer of `/manifest.webmanifest`.
    pub(crate) fn respond(&self, request: &HeaderMap, base: &str, assets: &Scope) -> Response {
        let text = self.manifest(base, assets);
        let hash = assets::content_hash(text.as_bytes());
        let tag = HeaderValue::try_from(format!("W/\"{hash}\"")).ok();
        let mut response = if assets::matches(request, tag.as_ref()) {
            StatusCode::NOT_MODIFIED.into_response()
        } else {
            ([(CONTENT_TYPE, "application/manifest+json")], text).into_response()
        };
        let headers = response.headers_mut();
        headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-cache"));
        if let Some(tag) = tag {
            headers.insert(ETAG, tag);
        }
        response
    }

    /// The elements of `<head>`. Each kind is written only when the document
    /// has none of that kind.
    pub(crate) fn head(&self, base: &str, assets: &Scope) -> Vec<View> {
        let link = |rel: &'static str, href: String| -> View {
            el("link").attr("rel", rel).attr("href", href).into()
        };
        let mut head = vec![link(
            "manifest",
            base_path::join(base, &format!("/{MANIFEST}")),
        )];
        let app = &self.app;
        let dark = app.theme_color_dark.is_some();
        for (color, scheme) in [(&app.theme_color, "light"), (&app.theme_color_dark, "dark")] {
            let Some(color) = color else { continue };
            let meta = el("meta")
                .attr("name", "theme-color")
                .attr("content", color.clone());
            head.push(if dark {
                meta.attr("media", format!("(prefers-color-scheme: {scheme})"))
                    .into()
            } else {
                meta.into()
            });
        }
        if let Some(path) = &app.apple_touch_icon {
            head.push(link("apple-touch-icon", assets.url(path)));
        }
        head
    }
}

fn is_hex_color(value: &str) -> bool {
    value.strip_prefix('#').is_some_and(|digits| {
        matches!(digits.len(), 3 | 4 | 6 | 8) && digits.bytes().all(|b| b.is_ascii_hexdigit())
    })
}

fn is_app_path(path: &str) -> bool {
    path.starts_with('/')
        && !path.starts_with("//")
        && !path.contains(|c: char| c == '\\' || c.is_control())
}
