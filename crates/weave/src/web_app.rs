//! The name, the colors and the icons of an app on the home screen (ADR 0025).

/// How the app is shown: the `display` member of the web manifest.
#[derive(Clone, Copy)]
pub enum Display {
    Fullscreen,
    Standalone,
    MinimalUi,
    Browser,
}

/// Give it to [`crate::App::web_app`].
#[derive(Clone)]
pub struct WebApp;

impl WebApp {
    pub fn new(_name: &str) -> Self {
        Self
    }
    pub fn short_name(self, _name: &str) -> Self {
        self
    }
    pub fn description(self, _text: &str) -> Self {
        self
    }
    pub fn theme_color(self, _color: &str) -> Self {
        self
    }
    pub fn theme_color_dark(self, _color: &str) -> Self {
        self
    }
    pub fn background_color(self, _color: &str) -> Self {
        self
    }
    pub fn start_url(self, _path: &str) -> Self {
        self
    }
    pub fn display(self, _display: Display) -> Self {
        self
    }
    pub fn lang(self, _language: &str) -> Self {
        self
    }
    pub fn icon(self, _path: &str) -> Self {
        self
    }
    pub fn maskable_icon(self, _path: &str) -> Self {
        self
    }
    pub fn apple_touch_icon(self, _path: &str) -> Self {
        self
    }
}
