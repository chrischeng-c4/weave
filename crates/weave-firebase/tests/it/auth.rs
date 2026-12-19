//! The check of Firebase Auth ID tokens. No test uses the network.

use std::process::Command;
use std::sync::OnceLock;

use axum::body::Body;
use axum::http::header::AUTHORIZATION;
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
use weave_firebase::{AuthError, FirebaseAuth, FirebaseAuthClaims};

const PROJECT: &str = "demo-weave";
const KID: &str = "auth-key";
const UID: &str = "uid-alice";

/// The variables of Cloud Run (services, jobs, worker pools) and App Engine.
const MANAGED: [&str; 9] = [
    "K_SERVICE",
    "K_REVISION",
    "K_CONFIGURATION",
    "CLOUD_RUN_JOB",
    "CLOUD_RUN_EXECUTION",
    "CLOUD_RUN_WORKER_POOL",
    "CLOUD_RUN_REVISION",
    "GAE_SERVICE",
    "GAE_ENV",
];

/// Set in a child process of a test.
const CHILD: &str = "WEAVE_FIREBASE_TEST_CHILD";

struct TestKey {
    private: EncodingKey,
    modulus: Vec<u8>,
    key_set: String,
}

fn new_key() -> TestKey {
    let private = rsa::PrivateKey::generate();
    let der = private.to_pkcs1_der().expect("DER");
    let modulus = private.n_bytes().to_vec();
    let key_set = json!({ "keys": [{
        "kty": "RSA", "use": "sig", "alg": "RS256", "kid": KID,
        "n": URL_SAFE_NO_PAD.encode(&modulus),
        "e": URL_SAFE_NO_PAD.encode(private.e_bytes()),
    }] });
    TestKey {
        private: EncodingKey::from_rsa_der(der.as_bytes()),
        modulus,
        key_set: key_set.to_string(),
    }
}

fn key() -> &'static TestKey {
    static KEY: OnceLock<TestKey> = OnceLock::new();
    KEY.get_or_init(new_key)
}

fn verifier() -> FirebaseAuth {
    FirebaseAuth::with_keys(PROJECT, &key().key_set).expect("verifier")
}

fn claims() -> Value {
    let now = get_current_timestamp();
    json!({
        "iss": format!("https://securetoken.google.com/{PROJECT}"),
        "aud": PROJECT,
        "sub": UID,
        "iat": now,
        "auth_time": now,
        "exp": now + 3600,
        "email": "alice@example.com",
        "email_verified": true,
        "name": "Alice",
        "picture": "https://example.com/alice.png",
    })
}

/// The claims with one claim changed. `Value::Null` removes it.
fn with(name: &str, value: Value) -> Value {
    let mut claims = claims();
    if value.is_null() {
        claims.as_object_mut().expect("object").remove(name);
    } else {
        claims[name] = value;
    }
    claims
}

fn header() -> Header {
    let mut header = Header::new(Algorithm::RS256);
    header.kid = Some(KID.to_owned());
    header
}

fn signed(claims: &Value) -> String {
    encode(&header(), claims, &key().private).expect("token")
}

fn unsigned(claims: &Value) -> String {
    let header = URL_SAFE_NO_PAD.encode(r#"{"alg":"none","typ":"JWT"}"#);
    let payload = URL_SAFE_NO_PAD.encode(claims.to_string());
    format!("{header}.{payload}.")
}

async fn call(auth: &FirebaseAuth, path: &str, value: Option<&str>) -> (StatusCode, String) {
    let router = Router::new().route(
        "/api/me/{item}",
        get(|Extension(claims): Extension<FirebaseAuthClaims>| async move { claims.uid }),
    );
    let mut request = Request::builder().uri(path);
    if let Some(value) = value {
        request = request.header(AUTHORIZATION, value);
    }
    let response = auth
        .protect(router)
        .oneshot(request.body(Body::empty()).expect("request"))
        .await
        .expect("response");
    let status = response.status();
    let body = response.into_body().collect().await.expect("body");
    (
        status,
        String::from_utf8_lossy(&body.to_bytes()).into_owned(),
    )
}

/// Runs one test of this binary again, in a process of its own, with the
/// variables of Cloud Run removed and `env` added. The result is its standard
/// error stream.
fn run_child(test: &str, env: &[(&str, &str)]) -> String {
    let mut command = Command::new(std::env::current_exe().expect("test binary"));
    command.args(["--exact", test, "--nocapture", "--test-threads=1"]);
    for name in MANAGED {
        command.env_remove(name);
    }
    command.env(CHILD, "1").envs(env.iter().copied());
    let output = command.output().expect("child process");
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{stdout}\n{stderr}");
    assert!(stdout.contains("1 passed"), "{stdout}");
    stderr
}

fn is_child() -> bool {
    std::env::var_os(CHILD).is_some()
}

#[test]
fn settings_are_checked() {
    for bad in ["", "bad/project", "has space", "proj?x=1", "proj.name"] {
        assert_eq!(
            FirebaseAuth::new(bad).err(),
            Some(AuthError::InvalidProjectId),
            "{bad:?}"
        );
    }
    assert_eq!(
        FirebaseAuth::with_keys(PROJECT, "not-json").err(),
        Some(AuthError::KeySet)
    );
    assert!(FirebaseAuth::new("my-project-123").is_ok());
}

#[tokio::test]
async fn a_valid_token_reaches_the_route_with_its_claims() {
    let token = signed(&claims());
    assert_eq!(
        verifier().verify(&token).await,
        Ok(FirebaseAuthClaims {
            uid: UID.to_owned(),
            email: Some("alice@example.com".to_owned()),
            email_verified: true,
            name: Some("Alice".to_owned()),
            picture: Some("https://example.com/alice.png".to_owned()),
        })
    );
    for scheme in ["Bearer", "bearer"] {
        let value = format!("{scheme} {token}");
        let answer = call(&verifier(), "/api/me/1", Some(&value)).await;
        assert_eq!(answer, (StatusCode::OK, UID.to_owned()));
    }
    let longest = "u".repeat(128);
    let token = signed(&with("sub", json!(longest)));
    assert_eq!(verifier().verify(&token).await.map(|c| c.uid), Ok(longest));
}

#[tokio::test]
async fn only_rs256_with_a_known_kid_is_accepted() {
    let claims = claims();
    let mut hs256 = Header::new(Algorithm::HS256);
    hs256.kid = Some(KID.to_owned());
    let secret = EncodingKey::from_secret(&key().modulus).expect("secret");
    let hs256 = encode(&hs256, &claims, &secret).expect("token");
    let mut rs384 = header();
    rs384.alg = Algorithm::RS384;
    let rs384 = encode(&rs384, &claims, &key().private).expect("token");
    let wrong_key = encode(&header(), &claims, &new_key().private).expect("token");
    for token in [
        unsigned(&claims),
        hs256,
        rs384,
        wrong_key,
        "not-a-jwt".into(),
    ] {
        assert_eq!(
            verifier().verify(&token).await,
            Err(AuthError::InvalidToken),
            "{token}"
        );
    }
    for kid in [None, Some("unknown".to_owned())] {
        let mut header = header();
        header.kid = kid;
        let token = encode(&header, &claims, &key().private).expect("token");
        assert_eq!(verifier().verify(&token).await, Err(AuthError::MissingKey));
    }
}

/// Claims that are wrong in one place.
fn wrong_claims() -> Vec<Value> {
    let now = get_current_timestamp();
    let mut wrong = vec![
        with("aud", json!("other")),
        with("aud", json!([PROJECT, "other"])),
        with("iss", json!("https://securetoken.google.com/other")),
        with(
            "iss",
            json!([format!("https://securetoken.google.com/{PROJECT}")]),
        ),
        with("exp", json!(now - 3600)),
        with("iat", json!(now + 3600)),
        with("auth_time", json!(now + 3600)),
        with("sub", json!("")),
        with("sub", json!("u".repeat(129))),
        with("sub", json!(7)),
    ];
    for name in ["aud", "iss", "exp", "iat", "auth_time", "sub"] {
        wrong.push(with(name, Value::Null));
    }
    wrong
}

#[tokio::test]
async fn each_claim_is_checked() {
    for claims in wrong_claims() {
        assert_eq!(
            verifier().verify(&signed(&claims)).await,
            Err(AuthError::InvalidToken),
            "{claims}"
        );
    }
}

#[tokio::test]
async fn a_bad_token_gets_401_and_another_user_403_with_no_body() {
    let token = signed(&claims());
    let bearer = format!("Bearer {token}");
    let empty = |status| (status, String::new());
    for value in [
        None,
        Some("Basic abc"),
        Some("Bearer "),
        Some("Bearer junk"),
    ] {
        let answer = call(&verifier(), "/api/me/1", value).await;
        assert_eq!(answer, empty(StatusCode::UNAUTHORIZED), "{value:?}");
    }
    for allowed in [vec!["uid-bob"], vec![]] {
        let auth = verifier().allow_uids(allowed);
        assert_eq!(auth.verify(&token).await, Err(AuthError::ForbiddenUid));
        let answer = call(&auth, "/api/me/1", Some(&bearer)).await;
        assert_eq!(answer, empty(StatusCode::FORBIDDEN));
    }
    let auth = verifier().allow_uids(["uid-bob", UID]);
    let answer = call(&auth, "/api/me/1", Some(&bearer)).await;
    assert_eq!(answer, (StatusCode::OK, UID.to_owned()));
}

#[tokio::test]
async fn an_unsigned_token_is_refused_while_emulator_mode_is_off() {
    let token = unsigned(&claims());
    let off = verifier().emulator(false).expect("off is always allowed");
    for auth in [verifier(), off] {
        assert_eq!(auth.verify(&token).await, Err(AuthError::InvalidToken));
        let answer = call(&auth, "/api/me/1", Some(&format!("Bearer {token}"))).await;
        assert_eq!(answer, (StatusCode::UNAUTHORIZED, String::new()));
    }
}

#[test]
fn emulator_mode_asks_for_a_demo_project() {
    for project in ["my-project", "demo", "demo-", "my-demo-project", "DEMO-x"] {
        let auth = FirebaseAuth::new(project).expect("verifier");
        assert_eq!(
            auth.emulator(true).err(),
            Some(AuthError::EmulatorProject),
            "{project}"
        );
        let auth = FirebaseAuth::new(project).expect("verifier");
        assert!(auth.emulator(false).is_ok(), "{project}");
    }
}

#[tokio::test]
async fn emulator_mode_accepts_unsigned_tokens_and_checks_their_claims() {
    if !is_child() {
        run_child(
            "auth::emulator_mode_accepts_unsigned_tokens_and_checks_their_claims",
            &[],
        );
        return;
    }
    let auth = verifier().emulator(true).expect("demo project");
    let token = unsigned(&claims());
    assert_eq!(auth.verify(&token).await.map(|c| c.uid), Ok(UID.to_owned()));
    for claims in wrong_claims() {
        assert_eq!(
            auth.verify(&unsigned(&claims)).await,
            Err(AuthError::InvalidToken),
            "{claims}"
        );
    }
    // An unsigned token has no signature part.
    for bad in [format!("{token}c2ln"), format!("{token}.")] {
        assert_eq!(auth.verify(&bad).await, Err(AuthError::InvalidToken));
    }
    let restricted = auth.allow_uids(["uid-bob"]);
    assert_eq!(
        restricted.verify(&token).await,
        Err(AuthError::ForbiddenUid)
    );
}

#[test]
fn emulator_mode_does_not_turn_on_on_a_managed_platform() {
    if !is_child() {
        for name in MANAGED {
            run_child(
                "auth::emulator_mode_does_not_turn_on_on_a_managed_platform",
                &[(name, "value")],
            );
        }
        return;
    }
    let auth = || FirebaseAuth::new(PROJECT).expect("verifier");
    assert_eq!(
        auth().emulator(true).err(),
        Some(AuthError::EmulatorOnManagedPlatform)
    );
    assert!(auth().emulator(false).is_ok());
}

#[test]
fn emulator_mode_says_so_on_standard_error() {
    if !is_child() {
        let stderr = run_child("auth::emulator_mode_says_so_on_standard_error", &[]);
        assert!(stderr.contains("emulator mode is on"), "{stderr}");
        assert!(stderr.contains("demo-weave"), "{stderr}");
        return;
    }
    assert!(verifier().emulator(true).is_ok());
}

#[tokio::test]
async fn the_log_has_the_reason_and_no_token_or_address() {
    if !is_child() {
        let stderr = run_child("auth::the_log_has_the_reason_and_no_token_or_address", &[]);
        assert!(stderr.contains("/api/me/{item}"), "{stderr}");
        assert!(
            stderr.contains("the Firebase Auth token is invalid"),
            "{stderr}"
        );
        assert!(stderr.contains("the user ID is not allowed"), "{stderr}");
        for secret in ["eyJ", "alice@example.com", "bob@example.com", UID] {
            assert!(!stderr.contains(secret), "{secret} is in {stderr}");
        }
        return;
    }
    let path = "/api/me/bob@example.com";
    let expired = signed(&with("exp", json!(1)));
    call(&verifier(), path, Some(&format!("Bearer {expired}"))).await;
    let other = verifier().allow_uids(["uid-bob"]);
    call(&other, path, Some(&format!("Bearer {}", signed(&claims())))).await;
}

#[tokio::test]
async fn a_key_that_cannot_be_read_accepts_nothing() {
    let set = json!({ "keys": [{ "kty": "RSA", "kid": KID, "n": "!!!", "e": "AQAB" }] });
    let auth = FirebaseAuth::with_keys(PROJECT, &set.to_string()).expect("verifier");
    let token = signed(&claims());
    assert_eq!(auth.verify(&token).await, Err(AuthError::MissingKey));
}

#[test]
fn each_error_has_a_message() {
    for error in [
        AuthError::InvalidProjectId,
        AuthError::KeySet,
        AuthError::EmulatorProject,
        AuthError::EmulatorOnManagedPlatform,
        AuthError::MissingHeader,
        AuthError::InvalidToken,
        AuthError::ForbiddenUid,
        AuthError::MissingKey,
    ] {
        assert!(!error.to_string().is_empty(), "{error:?}");
    }
}

#[tokio::test]
async fn an_expired_token_has_60_seconds_of_leeway() {
    let now = get_current_timestamp();
    let late = signed(&with("exp", json!(now - 30)));
    assert_eq!(
        verifier().verify(&late).await.map(|c| c.uid),
        Ok(UID.to_owned())
    );
    let too_late = signed(&with("exp", json!(now - 90)));
    assert_eq!(
        verifier().verify(&too_late).await,
        Err(AuthError::InvalidToken)
    );
}

#[tokio::test]
async fn emulator_mode_accepts_no_other_algorithm_and_no_wrong_key() {
    if !is_child() {
        run_child(
            "auth::emulator_mode_accepts_no_other_algorithm_and_no_wrong_key",
            &[],
        );
        return;
    }
    let auth = verifier().emulator(true).expect("demo project");
    let payload = URL_SAFE_NO_PAD.encode(claims().to_string());
    for alg in ["None", "NONE", "nOnE", "HS256", "RS256"] {
        let header = json!({ "alg": alg, "typ": "JWT", "kid": KID });
        let header = URL_SAFE_NO_PAD.encode(header.to_string());
        let token = format!("{header}.{payload}.");
        assert_eq!(
            auth.verify(&token).await,
            Err(AuthError::InvalidToken),
            "{alg}"
        );
    }
    let wrong_key = encode(&header(), &claims(), &new_key().private).expect("token");
    assert_eq!(auth.verify(&wrong_key).await, Err(AuthError::InvalidToken));
}

#[tokio::test]
async fn turning_emulator_mode_off_refuses_unsigned_tokens_again() {
    if !is_child() {
        run_child(
            "auth::turning_emulator_mode_off_refuses_unsigned_tokens_again",
            &[],
        );
        return;
    }
    let on = verifier().emulator(true).expect("demo project");
    let token = unsigned(&claims());
    assert!(on.verify(&token).await.is_ok());
    let off = on.emulator(false).expect("off is always allowed");
    assert_eq!(off.verify(&token).await, Err(AuthError::InvalidToken));
}

/// The behavior of `Router::route_layer`, which the documentation warns about.
#[tokio::test]
async fn protect_does_not_cover_a_fallback_or_a_later_route() {
    let router = Router::new()
        .route("/before", get(|| async { "before" }))
        .fallback(|| async { "fallback" });
    let router = verifier()
        .protect(router)
        .route("/after", get(|| async { "after" }));
    for (path, status) in [
        ("/before", StatusCode::UNAUTHORIZED),
        ("/after", StatusCode::OK),
        ("/nowhere", StatusCode::OK),
    ] {
        let request = Request::builder().uri(path).body(Body::empty());
        let response = router.clone().oneshot(request.expect("request")).await;
        assert_eq!(response.expect("response").status(), status, "{path}");
    }
}
