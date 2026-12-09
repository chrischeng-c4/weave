//! Integration tests of `weave-firebase`. They do not use the network.

use weave_firebase::{Analytics, AppCheckProvider, Consent, Firebase, FirebaseConfig};

fn config() -> FirebaseConfig {
    FirebaseConfig {
        api_key: "test-api-key".to_owned(),
        project_id: "test-project".to_owned(),
        app_id: "1:1234:web:abcd".to_owned(),
        measurement_id: Some("G-TEST".to_owned()),
        ..FirebaseConfig::default()
    }
}

fn html(firebase: &Firebase) -> String {
    weave_view::render(firebase.script()).html
}

#[test]
fn script_imports_the_sdk_and_holds_the_config() {
    let firebase = Firebase::new(config())
        .analytics(Analytics::new())
        .app_check(AppCheckProvider::RecaptchaEnterprise("site-key".to_owned()));
    let html = html(&firebase);
    assert!(html.starts_with("<script type=\"module\">"), "{html}");
    assert!(html.ends_with("</script>"), "{html}");
    for part in [
        "https://www.gstatic.com/firebasejs/13.4.0/firebase-app.js",
        "https://www.gstatic.com/firebasejs/13.4.0/firebase-app-check.js",
        "https://www.gstatic.com/firebasejs/13.4.0/firebase-analytics.js",
        "initializeApp({",
        "\"appId\":\"1:1234:web:abcd\"",
        "\"apiKey\":\"test-api-key\"",
        "\"measurementId\":\"G-TEST\"",
        "new ReCaptchaEnterpriseProvider(\"site-key\")",
        "isTokenAutoRefreshEnabled:true",
        "window.__weaveFirebase=api",
    ] {
        assert!(html.contains(part), "{part} is not in {html}");
    }
    // A field without a value is not in the configuration.
    assert!(!html.contains("authDomain"), "{html}");
    // The debug provider is off at the start.
    assert!(!html.contains("FIREBASE_APPCHECK_DEBUG_TOKEN"), "{html}");
    let other = html.replace("13.4.0", "13.5.1");
    assert_eq!(self::html(&firebase.sdk_version("13.5.1")), other);
}

#[test]
fn script_has_only_the_products_that_are_on() {
    let plain = html(&Firebase::new(config()));
    assert!(plain.contains("firebase-app.js"), "{plain}");
    assert!(!plain.contains("firebase-analytics.js"), "{plain}");
    assert!(!plain.contains("firebase-app-check.js"), "{plain}");
    assert!(!plain.contains("getAnalytics"), "{plain}");
    assert!(!plain.contains("initializeAppCheck"), "{plain}");

    let analytics = html(&Firebase::new(config()).analytics(Analytics::new()));
    assert!(analytics.contains("firebase-analytics.js"), "{analytics}");
    assert!(!analytics.contains("firebase-app-check.js"), "{analytics}");
    assert!(
        !analytics.contains("setConsent(state(false))"),
        "{analytics}"
    );

    let provider = AppCheckProvider::RecaptchaV3("v3-key".to_owned());
    let app_check = html(&Firebase::new(config()).app_check(provider.clone()));
    assert!(app_check.contains("firebase-app-check.js"), "{app_check}");
    assert!(
        app_check.contains("new ReCaptchaV3Provider(\"v3-key\")"),
        "{app_check}"
    );
    assert!(!app_check.contains("firebase-analytics.js"), "{app_check}");

    let debug = html(
        &Firebase::new(config())
            .app_check(provider)
            .app_check_debug(true),
    );
    let flag = debug
        .find("self.FIREBASE_APPCHECK_DEBUG_TOKEN=true;")
        .expect("the debug flag is in the script");
    let start = debug
        .find("initializeAppCheck(app")
        .expect("App Check starts");
    assert!(flag < start, "{debug}");
    // Without App Check the debug flag does nothing.
    let alone = html(&Firebase::new(config()).app_check_debug(true));
    assert!(!alone.contains("FIREBASE_APPCHECK_DEBUG_TOKEN"), "{alone}");
}

#[test]
fn config_text_cannot_close_the_script() {
    let mut config = config();
    config.app_id = "</script><script>alert(1)</script><!--".to_owned();
    let key = "\"));</script><img src=x>".to_owned();
    let firebase = Firebase::new(config).app_check(AppCheckProvider::RecaptchaEnterprise(key));
    let html = html(&firebase);
    assert_eq!(html.matches("</script").count(), 1, "{html}");
    assert_eq!(html.matches("<script").count(), 1, "{html}");
    assert!(html.ends_with("</script>"), "{html}");
    assert!(!html.contains("<!--"), "{html}");
    assert!(!html.contains("<img"), "{html}");
    assert!(
        html.contains("\\u003c/script>\\u003cscript>alert(1)"),
        "{html}"
    );
    // The key stays inside its JSON string.
    assert!(
        html.contains("(\"\\\"));\\u003c/script>\\u003cimg src=x>\")"),
        "{html}"
    );
}

#[test]
fn bad_sdk_version_gives_no_script() {
    for version in [
        "",
        "latest",
        "13.4.0/../x",
        "13..0",
        "13.4.0\"",
        "13.4.0 ",
        ".13",
    ] {
        let html = html(&Firebase::new(config()).sdk_version(version));
        assert_eq!(html, "", "{version:?}");
    }
    let html = html(&Firebase::new(config()).sdk_version("14.0.0"));
    assert!(
        html.contains("/firebasejs/14.0.0/firebase-app.js"),
        "{html}"
    );
}

#[test]
fn consent_denied_is_set_before_analytics() {
    let analytics = Analytics::new().consent(Consent::Denied);
    let html = html(&Firebase::new(config()).analytics(analytics));
    let denied = html
        .find("setConsent(state(false));")
        .expect("the consent is set");
    let start = html.find("getAnalytics(app)").expect("Analytics starts");
    assert!(denied < start, "{html}");
    assert!(html.contains("api.consent=value=>setConsent("), "{html}");
}
