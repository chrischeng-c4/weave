//! The Firebase settings of the example. They come from the environment.
//!
//! Without the variables the values are placeholders. The page still renders,
//! but Firebase refuses the placeholders, and each token is refused.

use weave_firebase::{Analytics, AppCheck, AppCheckProvider, Consent, Firebase, FirebaseConfig};

fn var(name: &str, placeholder: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| placeholder.to_owned())
}

/// Firebase for the browser: Analytics without consent at the start, and App
/// Check with reCAPTCHA Enterprise.
pub fn firebase() -> Firebase {
    let config = FirebaseConfig {
        api_key: var("FIREBASE_API_KEY", "placeholder-api-key"),
        project_id: var("FIREBASE_PROJECT_ID", "placeholder-project"),
        app_id: var("FIREBASE_APP_ID", "1:000000000000:web:0000000000000000"),
        measurement_id: Some(var("FIREBASE_MEASUREMENT_ID", "G-0000000000")),
        ..FirebaseConfig::default()
    };
    let site_key = var("FIREBASE_RECAPTCHA_KEY", "placeholder-site-key");
    Firebase::new(config)
        .analytics(Analytics::new().consent(Consent::Denied))
        .app_check(AppCheckProvider::RecaptchaEnterprise(site_key))
        // `FIREBASE_APPCHECK_DEBUG=1` is for your own machine. See the README.
        .app_check_debug(std::env::var("FIREBASE_APPCHECK_DEBUG").is_ok_and(|value| value == "1"))
}

/// The verifier of App Check tokens for the project.
///
/// # Panics
///
/// When `FIREBASE_PROJECT_NUMBER` is set and is not a number.
pub fn app_check() -> AppCheck {
    AppCheck::new(&var("FIREBASE_PROJECT_NUMBER", "000000000000"))
        .expect("FIREBASE_PROJECT_NUMBER is the number of the Firebase project")
}
