//! Integration tests of `weave-firebase`. They do not use the network.

use std::sync::OnceLock;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::routing::get;
use axum::{Extension, Router};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use http_body_util::BodyExt;
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode, get_current_timestamp};
use rsa::Generate as _;
use rsa::pkcs1::EncodeRsaPrivateKey as _;
use rsa::traits::PublicKeyParts as _;
use serde_json::{Value, json};
use tower::ServiceExt;
use weave_firebase::{
    Analytics, AppCheck, AppCheckClaims, AppCheckError, AppCheckProvider, Consent, Firebase,
    FirebaseConfig, HEADER,
};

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
        "const api={app,token:",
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

// App Check on the server. The key pair is made when the tests run. It is
// not in a file.

const PROJECT: &str = "1234567890";
const APP_ID: &str = "1:1234567890:web:abcdef";
const KID: &str = "key-1";

struct TestKey {
    private: EncodingKey,
    /// The modulus of the public key, for the test of `HS256`.
    modulus: Vec<u8>,
    /// The public key as a JSON Web Key Set.
    key_set: String,
}

fn key() -> &'static TestKey {
    static KEY: OnceLock<TestKey> = OnceLock::new();
    KEY.get_or_init(|| {
        let private = rsa::PrivateKey::generate();
        let der = private.to_pkcs1_der().expect("the key has a DER form");
        let modulus = private.n_bytes().to_vec();
        let key_set = json!({ "keys": [{
            "kty": "RSA",
            "use": "sig",
            "alg": "RS256",
            "kid": KID,
            "n": URL_SAFE_NO_PAD.encode(&modulus),
            "e": URL_SAFE_NO_PAD.encode(private.e_bytes()),
        }] });
        TestKey {
            private: EncodingKey::from_rsa_der(der.as_bytes()),
            modulus,
            key_set: key_set.to_string(),
        }
    })
}

fn app_check() -> AppCheck {
    AppCheck::with_keys(PROJECT, &key().key_set).expect("the settings are valid")
}

fn header() -> Header {
    let mut header = Header::new(Algorithm::RS256);
    header.kid = Some(KID.to_owned());
    header
}

/// The claims of a token that App Check makes for the test project.
fn claims() -> Value {
    let now = get_current_timestamp();
    json!({
        "sub": APP_ID,
        "iss": format!("https://firebaseappcheck.googleapis.com/{PROJECT}"),
        "aud": [format!("projects/{PROJECT}"), "projects/test-project"],
        "iat": now,
        "exp": now + 3600,
    })
}

fn sign(header: &Header, claims: &Value) -> String {
    encode(header, claims, &key().private).expect("the token is signed")
}

fn good_token() -> String {
    sign(&header(), &claims())
}

#[tokio::test]
async fn valid_token_is_accepted() {
    let claims = app_check()
        .verify(&good_token())
        .await
        .expect("the token is valid");
    assert_eq!(claims.app_id, APP_ID);
}

#[tokio::test]
async fn token_is_refused() {
    let with = |name: &str, value: Value| {
        let mut claims = claims();
        claims[name] = value;
        claims
    };
    let without = |name: &str| {
        let mut claims = claims();
        claims.as_object_mut().expect("an object").remove(name);
        claims
    };
    let past = get_current_timestamp() - 3600;

    let mut no_type = header();
    no_type.typ = None;
    let mut other_type = header();
    other_type.typ = Some("at+jwt".to_owned());
    let mut other_kid = header();
    other_kid.kid = Some("key-2".to_owned());
    let mut no_kid = header();
    no_kid.kid = None;

    // A token with `HS256` whose secret is the public key: the old attack on
    // a verifier that trusts the `alg` of the token.
    let mut hs256 = Header::new(Algorithm::HS256);
    hs256.kid = Some(KID.to_owned());
    let secret = EncodingKey::from_secret(&key().modulus).expect("a secret");
    let hs256 = encode(&hs256, &claims(), &secret).expect("the token is signed");

    // The claims of another app, with the signature of the good token.
    let good = good_token();
    let other = sign(&header(), &with("sub", json!("1:1:web:other")));
    let good_parts: Vec<&str> = good.split('.').collect();
    let other_parts: Vec<&str> = other.split('.').collect();
    let changed = format!("{}.{}.{}", good_parts[0], other_parts[1], good_parts[2]);

    let cases = [
        (
            "expired",
            sign(&header(), &with("exp", json!(past))),
            AppCheckError::Expired,
        ),
        (
            "issuer of another project",
            sign(
                &header(),
                &with("iss", json!("https://firebaseappcheck.googleapis.com/999")),
            ),
            AppCheckError::Issuer,
        ),
        (
            "issuer that is not App Check",
            sign(
                &header(),
                &with(
                    "iss",
                    json!(format!("https://securetoken.google.com/{PROJECT}")),
                ),
            ),
            AppCheckError::Issuer,
        ),
        (
            "audience without the project",
            sign(&header(), &with("aud", json!(["projects/999"]))),
            AppCheckError::Audience,
        ),
        (
            "no expiry",
            sign(&header(), &without("exp")),
            AppCheckError::Claims,
        ),
        (
            "no subject",
            sign(&header(), &without("sub")),
            AppCheckError::Claims,
        ),
        ("HS256", hs256, AppCheckError::Algorithm),
        ("no type", sign(&no_type, &claims()), AppCheckError::Type),
        (
            "another type",
            sign(&other_type, &claims()),
            AppCheckError::Type,
        ),
        (
            "unknown key",
            sign(&other_kid, &claims()),
            AppCheckError::UnknownKey,
        ),
        (
            "no key id",
            sign(&no_kid, &claims()),
            AppCheckError::UnknownKey,
        ),
        ("changed claims", changed, AppCheckError::Signature),
        (
            "no signature",
            format!("{}.{}.", good_parts[0], good_parts[1]),
            AppCheckError::Signature,
        ),
        ("not a token", "abc".to_owned(), AppCheckError::Malformed),
        ("empty", String::new(), AppCheckError::Malformed),
    ];
    let app_check = app_check();
    for (name, token, reason) in cases {
        assert_eq!(app_check.verify(&token).await, Err(reason), "{name}");
    }

    // A project number is made of digits. No other text gets into the issuer.
    for number in ["", "test-project", "123/../456", "123 "] {
        assert_eq!(
            AppCheck::new(number).err(),
            Some(AppCheckError::ProjectNumber),
            "{number:?}"
        );
    }
    assert_eq!(
        AppCheck::with_keys(PROJECT, "not json").err(),
        Some(AppCheckError::KeySet)
    );
    // Without a key, each token is refused.
    let empty = AppCheck::with_keys(PROJECT, "{\"keys\":[]}").expect("the settings are valid");
    assert_eq!(empty.verify(&good).await, Err(AppCheckError::UnknownKey));
}

/// The API of the test app: one route that gives the app ID of the token.
fn api() -> Router {
    Router::new().route(
        "/api/ping",
        get(|Extension(claims): Extension<AppCheckClaims>| async move { claims.app_id }),
    )
}

async fn page(_request: weave::PageRequest) -> weave::View {
    weave_view::el("p").child("home").into()
}

async fn call(router: Router, path: &str, headers: &[(&str, &str)]) -> (StatusCode, String) {
    let mut builder = Request::builder().uri(path);
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    let response = router
        .oneshot(builder.body(Body::empty()).expect("the request is valid"))
        .await
        .expect("the router does not fail");
    let status = response.status();
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("the body can be read")
        .to_bytes();
    let body = String::from_utf8(bytes.to_vec()).expect("the body is UTF-8");
    (status, body)
}

#[tokio::test]
async fn protected_route_needs_a_token() {
    let router = || app_check().protect(api());

    let (status, body) = call(router(), "/api/ping", &[]).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body, "");

    let expired = {
        let mut claims = claims();
        claims["exp"] = json!(get_current_timestamp() - 3600);
        sign(&header(), &claims)
    };
    for bad in ["abc", "", &expired] {
        let (status, body) = call(router(), "/api/ping", &[(HEADER, bad)]).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{bad}");
        // The client does not learn why.
        assert_eq!(body, "", "{bad}");
    }

    let good = good_token();
    let (status, body) = call(router(), "/api/ping", &[(HEADER, &good)]).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, APP_ID);
    // The name of a header has no case.
    let (status, _) = call(router(), "/api/ping", &[("X-Firebase-AppCheck", &good)]).await;
    assert_eq!(status, StatusCode::OK);
    // The token is not read from the URL or from another header.
    let in_url = format!("/api/ping?token={good}&x-firebase-appcheck={good}");
    let (status, _) = call(router(), &in_url, &[]).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let bearer = format!("Bearer {good}");
    let (status, _) = call(router(), "/api/ping", &[("authorization", &bearer)]).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn no_request_header_skips_the_check() {
    // Headers that other frameworks and proxies use for their own requests.
    // None of them turns the check off.
    let headers = [
        (
            "x-middleware-subrequest",
            "middleware:middleware:middleware",
        ),
        ("x-middleware-subrequest", "src/middleware"),
        ("x-forwarded-for", "127.0.0.1"),
        ("x-real-ip", "127.0.0.1"),
        ("x-forwarded-host", "localhost"),
        ("x-internal", "1"),
        ("x-weave-internal", "1"),
        ("x-firebase-appcheck-debug", "true"),
        ("x-appcheck-skip", "1"),
        ("x-original-url", "/"),
        ("x-rewrite-url", "/"),
        ("x-http-method-override", "OPTIONS"),
        ("host", "localhost"),
        ("origin", "http://localhost"),
        ("authorization", "Bearer admin"),
        ("cookie", "appcheck=ok"),
    ];
    for (name, value) in headers {
        let router = app_check().protect(api());
        let (status, body) = call(router, "/api/ping", &[(name, value)]).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{name}");
        assert_eq!(body, "", "{name}");
    }
    let router = app_check().protect(api());
    let (status, _) = call(router, "/api/ping", &headers).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn unprotected_routes_and_pages_stay_open() {
    let app = || {
        let open = Router::new().route("/api/open", get(|| async { "open" }));
        weave::App::new()
            .route("/", page)
            .merge(app_check().protect(api()).merge(open))
            .into_router()
    };
    let (status, body) = call(app(), "/", &[]).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("<p>home</p>"), "{body}");
    let (status, body) = call(app(), "/api/open", &[]).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, "open");
    let (status, _) = call(app(), "/api/none", &[]).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (status, _) = call(app(), "/api/ping", &[]).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, body) = call(app(), "/api/ping", &[(HEADER, &good_token())]).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, APP_ID);
}

#[tokio::test]
async fn app_allow_list_refuses_other_apps() {
    let token = good_token();
    let this = app_check().allow_apps(&[APP_ID, "1:1:web:second"]);
    assert_eq!(
        this.verify(&token).await.map(|claims| claims.app_id),
        Ok(APP_ID.to_owned())
    );
    let other = app_check().allow_apps(&["1:1:web:second"]);
    assert_eq!(
        other.verify(&token).await,
        Err(AppCheckError::AppNotAllowed)
    );
    let none = app_check().allow_apps(&[]);
    assert_eq!(none.verify(&token).await, Err(AppCheckError::AppNotAllowed));

    let (status, body) = call(other.protect(api()), "/api/ping", &[(HEADER, &token)]).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body, "");
}
