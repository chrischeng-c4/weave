//! Server-side verification of Firebase Auth ID tokens.

use std::fmt;
use std::sync::Arc;

use axum::Router;
use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::http::header::AUTHORIZATION;
use axum::middleware::{Next, from_fn_with_state};
use axum::response::{IntoResponse, Response};
use jsonwebtoken::{
    Algorithm, DecodingKey, Validation, decode, decode_header, get_current_timestamp,
};
use serde::Deserialize;

use crate::keys::Keys;

/// Clock skew leeway in seconds (matches `jsonwebtoken::Validation::default`).
const LEEWAY_SECS: u64 = 60;

/// Why a Firebase Auth token, or a setting of [`FirebaseAuth`], is refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum AuthError {
    /// The project ID is empty or contains invalid characters.
    InvalidProjectId,
    /// The request has no valid `Authorization: Bearer <token>` header.
    MissingHeader,
    /// The token is malformed, unsigned when disallowed, expired, or has
    /// invalid signature or claims.
    InvalidToken,
    /// The token's UID is not in the configured allow list.
    ForbiddenUid,
    /// No public key matches the token's `kid`, or the key set is unavailable.
    MissingKey,
}

impl fmt::Display for AuthError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidProjectId => "the Firebase project ID is invalid",
            Self::MissingHeader => "the request has no Bearer authorization token",
            Self::InvalidToken => "the Firebase Auth token is invalid",
            Self::ForbiddenUid => "the user UID is not allowed",
            Self::MissingKey => "no Firebase Auth public key matches the token",
        })
    }
}

impl std::error::Error for AuthError {}

/// Claims extracted from a verified Firebase Auth ID token. A protected route
/// reads this from request extensions via `Extension<FirebaseAuthClaims>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FirebaseAuthClaims {
    /// The Firebase user ID (`sub` claim).
    pub uid: String,
    /// The user's email address, if present in the token.
    pub email: Option<String>,
    /// Whether the email address is verified.
    pub email_verified: bool,
    /// The user's display name, if present in the token.
    pub name: Option<String>,
    /// The user's profile picture URL, if present in the token.
    pub picture: Option<String>,
}

/// Raw JWT header used to inspect `alg` in emulator mode.
#[derive(Deserialize)]
struct RawHeader {
    alg: Option<String>,
}

/// Claims decoded from a signed RS256 Firebase Auth ID token.
#[derive(Deserialize)]
struct SignedClaims {
    sub: String,
    iat: u64,
    #[serde(default)]
    email: Option<String>,
    #[serde(default)]
    email_verified: bool,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    picture: Option<String>,
}

/// Claims decoded from an unsigned Firebase Auth Emulator ID token.
#[derive(Deserialize)]
struct EmulatorClaims {
    iss: String,
    aud: String,
    sub: String,
    exp: u64,
    #[serde(default)]
    iat: Option<u64>,
    #[serde(default)]
    email: Option<String>,
    #[serde(default)]
    email_verified: bool,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    picture: Option<String>,
}

/// Server-side verifier for Firebase Auth ID tokens.
#[derive(Clone)]
pub struct FirebaseAuth {
    project_id: String,
    issuer: String,
    allowed_uids: Option<Arc<[String]>>,
    emulator: bool,
    keys: Arc<Keys>,
}

impl FirebaseAuth {
    /// Creates a verifier that fetches Firebase Auth public keys from Google.
    ///
    /// # Errors
    ///
    /// Returns [`AuthError::InvalidProjectId`] when `project_id` is empty or
    /// contains characters outside ASCII letters, digits and `-`.
    pub fn new(project_id: impl Into<String>) -> Result<Self, AuthError> {
        Self::build(project_id.into(), Keys::remote_firebase_auth())
    }

    /// Creates a verifier with a fixed JSON Web Key Set. Never uses the
    /// network. Intended for tests.
    ///
    /// # Errors
    ///
    /// Returns [`AuthError::InvalidProjectId`] or [`AuthError::MissingKey`].
    pub fn with_keys(project_id: impl Into<String>, key_set: &str) -> Result<Self, AuthError> {
        let set = serde_json::from_str(key_set).map_err(|_| AuthError::MissingKey)?;
        Self::build(project_id.into(), Keys::fixed(set))
    }

    fn build(project_id: String, keys: Keys) -> Result<Self, AuthError> {
        if project_id.is_empty()
            || !project_id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        {
            return Err(AuthError::InvalidProjectId);
        }
        let issuer = format!("https://securetoken.google.com/{project_id}");
        Ok(Self {
            project_id,
            issuer,
            allowed_uids: None,
            emulator: false,
            keys: Arc::new(keys),
        })
    }

    /// Restricts access to the listed Firebase UIDs. Without this call, any
    /// valid user of the project is accepted.
    #[must_use]
    pub fn allow_uids(mut self, uids: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.allowed_uids = Some(uids.into_iter().map(Into::into).collect());
        self
    }

    /// Allows unsigned `alg="none"` JWTs issued by the Firebase Auth Emulator
    /// when `enabled` is `true`. Off by default.
    ///
    /// Even in emulator mode, `aud`, `iss`, non-empty `sub`, `exp`, and any
    /// configured [`Self::allow_uids`] are still enforced.
    #[must_use]
    pub fn emulator(mut self, enabled: bool) -> Self {
        self.emulator = enabled;
        self
    }

    /// Verifies a Firebase Auth ID token and returns its claims.
    ///
    /// # Errors
    ///
    /// Returns [`AuthError`] describing why the token was refused. Do not send
    /// the error details to the client.
    pub async fn verify(&self, token: &str) -> Result<FirebaseAuthClaims, AuthError> {
        if self.emulator && is_alg_none(token) {
            return self.verify_emulator(token);
        }
        self.verify_signed(token).await
    }

    async fn verify_signed(&self, token: &str) -> Result<FirebaseAuthClaims, AuthError> {
        let header = decode_header(token).map_err(|_| AuthError::InvalidToken)?;
        if header.alg != Algorithm::RS256 {
            return Err(AuthError::InvalidToken);
        }
        let kid = header.kid.ok_or(AuthError::MissingKey)?;
        let jwk = self.keys.find(&kid).await.ok_or(AuthError::MissingKey)?;
        let key = DecodingKey::from_jwk(&jwk).map_err(|_| AuthError::MissingKey)?;

        let mut validation = Validation::new(Algorithm::RS256);
        validation.leeway = LEEWAY_SECS;
        validation.set_issuer(&[&self.issuer]);
        validation.set_audience(&[&self.project_id]);
        validation.set_required_spec_claims(&["exp", "iat", "iss", "aud", "sub"]);

        let data = decode::<SignedClaims>(token, &key, &validation)
            .map_err(|_| AuthError::InvalidToken)?;
        let claims = data.claims;
        if claims.sub.is_empty() {
            return Err(AuthError::InvalidToken);
        }
        let now = get_current_timestamp();
        if claims.iat > now.saturating_add(LEEWAY_SECS) {
            return Err(AuthError::InvalidToken);
        }
        self.check_allowed_uid(&claims.sub)?;
        Ok(FirebaseAuthClaims {
            uid: claims.sub,
            email: claims.email,
            email_verified: claims.email_verified,
            name: claims.name,
            picture: claims.picture,
        })
    }

    fn verify_emulator(&self, token: &str) -> Result<FirebaseAuthClaims, AuthError> {
        let mut parts = token.split('.');
        let (Some(_header_b64), Some(payload_b64), Some(sig_b64), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return Err(AuthError::InvalidToken);
        };
        if !sig_b64.is_empty() {
            return Err(AuthError::InvalidToken);
        }
        let payload_bytes = base64url_decode(payload_b64).ok_or(AuthError::InvalidToken)?;
        let claims: EmulatorClaims =
            serde_json::from_slice(&payload_bytes).map_err(|_| AuthError::InvalidToken)?;

        if claims.iss != self.issuer || claims.aud != self.project_id || claims.sub.is_empty() {
            return Err(AuthError::InvalidToken);
        }
        let now = get_current_timestamp();
        if now > claims.exp.saturating_add(LEEWAY_SECS) {
            return Err(AuthError::InvalidToken);
        }
        if let Some(iat) = claims.iat
            && iat > now.saturating_add(LEEWAY_SECS)
        {
            return Err(AuthError::InvalidToken);
        }
        self.check_allowed_uid(&claims.sub)?;
        Ok(FirebaseAuthClaims {
            uid: claims.sub,
            email: claims.email,
            email_verified: claims.email_verified,
            name: claims.name,
            picture: claims.picture,
        })
    }

    fn check_allowed_uid(&self, uid: &str) -> Result<(), AuthError> {
        if let Some(allowed) = &self.allowed_uids
            && !allowed.iter().any(|item| item == uid)
        {
            return Err(AuthError::ForbiddenUid);
        }
        Ok(())
    }

    /// Protects each route of `router` with Firebase Auth bearer token
    /// verification.
    ///
    /// Extracts `Authorization: Bearer <token>`, injects
    /// `Extension<FirebaseAuthClaims>` on success, returns `401` with an empty
    /// body on missing or invalid tokens, and returns `403` with an empty body
    /// when the UID is not in [`Self::allow_uids`]. Failure reasons are logged
    /// to standard error.
    ///
    /// # Panics
    ///
    /// Panics when `router` has no route (the rule of `Router::route_layer`).
    pub fn protect(&self, router: Router) -> Router {
        router.route_layer(from_fn_with_state(self.clone(), check_auth))
    }
}

async fn check_auth(
    State(auth): State<FirebaseAuth>,
    mut request: Request,
    next: Next,
) -> Response {
    let token = extract_bearer_token(&request);
    let Some(token) = token else {
        return refuse(&request, StatusCode::UNAUTHORIZED, AuthError::MissingHeader);
    };
    match auth.verify(&token).await {
        Ok(claims) => {
            request.extensions_mut().insert(claims);
            next.run(request).await
        }
        Err(AuthError::ForbiddenUid) => {
            refuse(&request, StatusCode::FORBIDDEN, AuthError::ForbiddenUid)
        }
        Err(error) => refuse(&request, StatusCode::UNAUTHORIZED, error),
    }
}

fn extract_bearer_token(request: &Request) -> Option<String> {
    let raw = request.headers().get(AUTHORIZATION)?.to_str().ok()?;
    let (scheme, token) = raw.split_once(' ')?;
    if scheme.eq_ignore_ascii_case("bearer") && !token.is_empty() {
        Some(token.to_owned())
    } else {
        None
    }
}

fn refuse(request: &Request, status: StatusCode, error: AuthError) -> Response {
    eprintln!(
        "weave-firebase: Firebase Auth refused {} {}: {error}",
        request.method(),
        request.uri().path()
    );
    status.into_response()
}

/// Returns `true` if `token` has a valid base64url JSON header with
/// `"alg": "none"`.
fn is_alg_none(token: &str) -> bool {
    let Some(header_b64) = token.split('.').next() else {
        return false;
    };
    let Some(bytes) = base64url_decode(header_b64) else {
        return false;
    };
    serde_json::from_slice::<RawHeader>(&bytes)
        .ok()
        .and_then(|header| header.alg)
        .is_some_and(|alg| alg == "none")
}

/// Decodes a base64url string (with or without `=` padding).
fn base64url_decode(input: &str) -> Option<Vec<u8>> {
    let trimmed = input.trim_end_matches('=');
    let bytes = trimmed.as_bytes();
    if bytes.len() % 4 == 1 {
        return None;
    }
    let mut out = Vec::with_capacity((bytes.len() * 3) / 4);
    let (chunks, rem) = bytes.as_chunks::<4>();
    for &[c0, c1, c2, c3] in chunks {
        let a = b64_val(c0)?;
        let b = b64_val(c1)?;
        let c = b64_val(c2)?;
        let d = b64_val(c3)?;
        out.push((a << 2) | (b >> 4));
        out.push((b << 4) | (c >> 2));
        out.push((c << 6) | d);
    }
    match rem {
        [] => {}
        &[r0, r1] => {
            let a = b64_val(r0)?;
            let b = b64_val(r1)?;
            out.push((a << 2) | (b >> 4));
        }
        &[r0, r1, r2] => {
            let a = b64_val(r0)?;
            let b = b64_val(r1)?;
            let c = b64_val(r2)?;
            out.push((a << 2) | (b >> 4));
            out.push((b << 4) | (c >> 2));
        }
        _ => return None,
    }
    Some(out)
}

fn b64_val(byte: u8) -> Option<u8> {
    match byte {
        b'A'..=b'Z' => Some(byte - b'A'),
        b'a'..=b'z' => Some(byte - b'a' + 26),
        b'0'..=b'9' => Some(byte - b'0' + 52),
        b'-' => Some(62),
        b'_' => Some(63),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::OnceLock;

    use axum::Extension;
    use axum::body::Body;
    use axum::http::Request;
    use axum::routing::get;
    use base64::Engine as _;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    use http_body_util::BodyExt;
    use jsonwebtoken::{EncodingKey, Header, encode};
    use rsa::Generate as _;
    use rsa::pkcs1::EncodeRsaPrivateKey as _;
    use rsa::traits::PublicKeyParts as _;
    use serde_json::{Value, json};
    use tower::ServiceExt;

    use super::*;

    const PROJECT_ID: &str = "demo-ember";
    const KID: &str = "auth-key-1";
    const UID: &str = "uid-alice";

    struct TestKey {
        private: EncodingKey,
        key_set: String,
    }

    fn test_key() -> &'static TestKey {
        static KEY: OnceLock<TestKey> = OnceLock::new();
        KEY.get_or_init(|| {
            let private = rsa::PrivateKey::generate();
            let der = private.to_pkcs1_der().expect("DER encoding");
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
                key_set: key_set.to_string(),
            }
        })
    }

    fn verifier() -> FirebaseAuth {
        FirebaseAuth::with_keys(PROJECT_ID, &test_key().key_set).expect("valid config")
    }

    fn signed_header() -> Header {
        let mut header = Header::new(Algorithm::RS256);
        header.kid = Some(KID.to_owned());
        header
    }

    fn base_claims() -> Value {
        let now = get_current_timestamp();
        json!({
            "iss": format!("https://securetoken.google.com/{PROJECT_ID}"),
            "aud": PROJECT_ID,
            "sub": UID,
            "iat": now,
            "exp": now + 3600,
            "email": "alice@example.com",
            "email_verified": true,
            "name": "Alice",
            "picture": "https://example.com/alice.png",
        })
    }

    fn sign(header: &Header, claims: &Value) -> String {
        encode(header, claims, &test_key().private).expect("signed token")
    }

    fn unsigned_emulator_token(claims: &Value) -> String {
        let header = URL_SAFE_NO_PAD.encode(r#"{"alg":"none","typ":"JWT"}"#);
        let payload = URL_SAFE_NO_PAD.encode(claims.to_string());
        format!("{header}.{payload}.")
    }

    fn protected_api(auth: FirebaseAuth) -> Router {
        let router = Router::new().route(
            "/api/me",
            get(|Extension(claims): Extension<FirebaseAuthClaims>| async move { claims.uid }),
        );
        auth.protect(router)
    }

    async fn call(router: Router, auth_header: Option<&str>) -> (StatusCode, String) {
        let mut builder = Request::builder().uri("/api/me");
        if let Some(value) = auth_header {
            builder = builder.header(AUTHORIZATION, value);
        }
        let response = router
            .oneshot(builder.body(Body::empty()).expect("request"))
            .await
            .expect("response");
        let status = response.status();
        let bytes = response
            .into_body()
            .collect()
            .await
            .expect("body")
            .to_bytes();
        let body = String::from_utf8(bytes.to_vec()).expect("utf8");
        (status, body)
    }

    #[test]
    fn rejects_invalid_project_ids() {
        for bad in ["", "bad/project", "has space", "proj?x=1", "proj.name"] {
            assert_eq!(
                FirebaseAuth::new(bad).err(),
                Some(AuthError::InvalidProjectId),
                "{bad:?}"
            );
        }
        assert!(FirebaseAuth::new("demo-ember-123").is_ok());
    }

    #[tokio::test]
    async fn accepts_valid_rs256_token() {
        let token = sign(&signed_header(), &base_claims());
        let claims = verifier()
            .verify(&token)
            .await
            .expect("valid token accepted");
        assert_eq!(
            claims,
            FirebaseAuthClaims {
                uid: UID.to_owned(),
                email: Some("alice@example.com".to_owned()),
                email_verified: true,
                name: Some("Alice".to_owned()),
                picture: Some("https://example.com/alice.png".to_owned()),
            }
        );

        let (status, body) =
            call(protected_api(verifier()), Some(&format!("Bearer {token}"))).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body, UID);
    }

    #[tokio::test]
    async fn rejects_wrong_aud_iss_expired_and_unknown_kid() {
        let with = |key: &str, value: Value| {
            let mut claims = base_claims();
            claims[key] = value;
            claims
        };

        let wrong_aud = sign(&signed_header(), &with("aud", json!("other-project")));
        assert_eq!(
            verifier().verify(&wrong_aud).await,
            Err(AuthError::InvalidToken)
        );

        let wrong_iss = sign(
            &signed_header(),
            &with("iss", json!("https://securetoken.google.com/other-project")),
        );
        assert_eq!(
            verifier().verify(&wrong_iss).await,
            Err(AuthError::InvalidToken)
        );

        let expired = sign(
            &signed_header(),
            &with("exp", json!(get_current_timestamp() - 3600)),
        );
        assert_eq!(
            verifier().verify(&expired).await,
            Err(AuthError::InvalidToken)
        );

        let future_iat = sign(
            &signed_header(),
            &with("iat", json!(get_current_timestamp() + 3600)),
        );
        assert_eq!(
            verifier().verify(&future_iat).await,
            Err(AuthError::InvalidToken)
        );

        let empty_sub = sign(&signed_header(), &with("sub", json!("")));
        assert_eq!(
            verifier().verify(&empty_sub).await,
            Err(AuthError::InvalidToken)
        );

        let mut bad_kid = signed_header();
        bad_kid.kid = Some("unknown-kid".to_owned());
        let unknown_kid = sign(&bad_kid, &base_claims());
        assert_eq!(
            verifier().verify(&unknown_kid).await,
            Err(AuthError::MissingKey)
        );
    }

    #[tokio::test]
    async fn protect_returns_401_on_missing_or_invalid_and_403_on_disallowed_uid() {
        let token = sign(&signed_header(), &base_claims());

        // Missing Authorization header -> 401 empty body.
        let (status, body) = call(protected_api(verifier()), None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(body, "");

        // Non-Bearer header -> 401 empty body.
        let (status, body) = call(protected_api(verifier()), Some("Basic abc")).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(body, "");

        // Invalid token -> 401 empty body.
        let (status, body) = call(protected_api(verifier()), Some("Bearer not-a-jwt")).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(body, "");

        // Disallowed UID -> ForbiddenUid and 403 empty body.
        let restricted = verifier().allow_uids(["uid-bob"]);
        assert_eq!(
            restricted.verify(&token).await,
            Err(AuthError::ForbiddenUid)
        );
        let (status, body) =
            call(protected_api(restricted), Some(&format!("Bearer {token}"))).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(body, "");

        // Allowlisted UID -> 200.
        let allowed = verifier().allow_uids(["uid-bob", UID]);
        let (status, body) = call(protected_api(allowed), Some(&format!("Bearer {token}"))).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body, UID);
    }

    #[tokio::test]
    async fn emulator_jwt_rejected_when_disabled_and_validated_when_enabled() {
        let token = unsigned_emulator_token(&base_claims());

        // Disabled by default -> rejected.
        assert_eq!(
            verifier().verify(&token).await,
            Err(AuthError::InvalidToken)
        );
        let (status, body) =
            call(protected_api(verifier()), Some(&format!("Bearer {token}"))).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(body, "");

        // Enabled + allowlisted -> accepted.
        let emu = verifier().emulator(true).allow_uids([UID]);
        let claims = emu.verify(&token).await.expect("emulator token accepted");
        assert_eq!(claims.uid, UID);
        assert_eq!(claims.email.as_deref(), Some("alice@example.com"));
        let (status, body) = call(protected_api(emu), Some(&format!("Bearer {token}"))).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body, UID);

        // Enabled + disallowed UID -> 403 ForbiddenUid.
        let emu_other = verifier().emulator(true).allow_uids(["uid-bob"]);
        assert_eq!(emu_other.verify(&token).await, Err(AuthError::ForbiddenUid));
        let (status, body) = call(protected_api(emu_other), Some(&format!("Bearer {token}"))).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(body, "");

        // Enabled still validates aud, iss, exp, and non-empty sub.
        let emu_open = verifier().emulator(true);
        let mut wrong_aud = base_claims();
        wrong_aud["aud"] = json!("wrong");
        assert_eq!(
            emu_open.verify(&unsigned_emulator_token(&wrong_aud)).await,
            Err(AuthError::InvalidToken)
        );

        let mut wrong_iss = base_claims();
        wrong_iss["iss"] = json!("https://securetoken.google.com/wrong");
        assert_eq!(
            emu_open.verify(&unsigned_emulator_token(&wrong_iss)).await,
            Err(AuthError::InvalidToken)
        );

        let mut expired = base_claims();
        expired["exp"] = json!(get_current_timestamp() - 3600);
        assert_eq!(
            emu_open.verify(&unsigned_emulator_token(&expired)).await,
            Err(AuthError::InvalidToken)
        );

        let mut empty_sub = base_claims();
        empty_sub["sub"] = json!("");
        assert_eq!(
            emu_open.verify(&unsigned_emulator_token(&empty_sub)).await,
            Err(AuthError::InvalidToken)
        );
    }
}
