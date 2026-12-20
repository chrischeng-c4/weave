//! The name, the colors and the icons on the home screen of a phone. `main.rs`
//! gives it to the app.

use weave::WebApp;

pub fn web_app() -> WebApp {
    // The icons are simple squares that were made for this example.
    WebApp::new("Weave guide")
        .short_name("Guide")
        .description("The second example app of weave.")
        .theme_color("#2456a6")
        .theme_color_dark("#10141c")
        .background_color("#ffffff")
        .icon("/icons/app-192.png")
        .icon("/icons/app-512.png")
        .maskable_icon("/icons/maskable-512.png")
        .apple_touch_icon("/icons/apple-180.png")
}
