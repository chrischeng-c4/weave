//! Server-side verification of Firebase Auth ID tokens.

use std::fmt;
use std::sync::Arc;

use axum::Router;
use axum::extract::{MatchedPath, Request, State};
use axum::http::StatusCode;
use axum::http::header::AUTHORIZATION;
use axum::middleware::{Next, from_fn_with_state};
use axum::response::{IntoResponse, Response};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use jsonwebtoken::{
    Algorithm, DecodingKey, Validation, decode, decode_header, get_current_timestamp,
};
use serde::Deserialize;

use crate::keys::Keys;

/// How far the clocks of Google and of this server can differ.
const LEEWAY: u64 = 60;

/// The longest user ID of Firebase Auth, in characters.
const MAX_UID: usize = 128;

/// The variables that Cloud Run (services, jobs, worker pools) and App Engine
/// set. Emulator mode does not turn on when one of them is there.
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

/// Why a Firebase Auth token, or a setting of [`FirebaseAuth`], is refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum AuthError {
    /// The project ID is empty or has a character that is not allowed.
    InvalidProjectId,
    /// The text of the key set is not a JSON Web Key Set.
    KeySet,
    /// Emulator mode asks for a project ID that starts with `demo-`.
    EmulatorProject,
    /// Emulator mode does not turn on where Cloud Run or App Engine runs the
    /// process.
    EmulatorOnManagedPlatform,
    /// The request has no `Authorization: Bearer <token>` header.
    MissingHeader,
    /// The token is malformed or expired, or its algorithm, signature or
    /// claims are wrong.
    InvalidToken,
    /// The user ID of the token is not in the allow list.
    ForbiddenUid,
    /// No public key matches the `kid` of the token, or no key is known.
    MissingKey,
}

impl fmt::Display for AuthError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidProjectId => "the Firebase project ID is invalid",
            Self::KeySet => "the key set is not a JSON Web Key Set",
            Self::EmulatorProject => "emulator mode needs a project ID that starts with demo-",
            Self::EmulatorOnManagedPlatform => {
                "emulator mode does not turn on on Cloud Run or App Engine"
            }
            Self::MissingHeader => "the request has no Bearer token",
            Self::InvalidToken => "the Firebase Auth token is invalid",
            Self::ForbiddenUid => "the user ID is not allowed",
            Self::MissingKey => "no Firebase Auth public key matches the token",
        })
    }
}

impl std::error::Error for AuthError {}

/// What a valid Firebase Auth ID token says. A protected route finds it in
/// the request extensions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FirebaseAuthClaims {
    /// The Firebase user ID: the claim `sub`.
    pub uid: String,
    /// The e-mail address of the user, when the token has one.
    pub email: Option<String>,
    /// Whether the e-mail address is verified.
    pub email_verified: bool,
    /// The display name of the user, when the token has one.
    pub name: Option<String>,
    /// The URL of the picture of the user, when the token has one.
    pub picture: Option<String>,
}

/// The claims of an ID token. `iss` and `aud` are one string each: a list is
/// not what Firebase sends.
#[derive(Deserialize)]
struct Claims {
    iss: String,
    aud: String,
    sub: String,
    exp: u64,
    iat: u64,
    auth_time: u64,
    #[serde(default)]
    email: Option<String>,
    #[serde(default)]
    email_verified: bool,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    picture: Option<String>,
}

/// The verifier of Firebase Auth ID tokens for one Firebase project.
///
/// It checks the signature and the claims of a token. It does not ask Firebase,
/// so it accepts a revoked token until the token expires.
///
/// When the public keys are old, a check waits for the new ones, at most until
/// 2 seconds after the request for them started. Then it uses the old keys,
/// up to 24 hours after they came. On a platform that limits the CPU after
/// a response, a slow request for the keys can stay unfinished.
#[derive(Clone)]
pub struct FirebaseAuth {
    project_id: String,
    issuer: String,
    uids: Option<Arc<[String]>>,
    emulator: bool,
    keys: Arc<Keys>,
}

impl FirebaseAuth {
    /// A verifier that gets the public keys of Firebase Auth from Google. The
    /// first check of a token makes the request.
    ///
    /// # Errors
    ///
    /// [`AuthError::InvalidProjectId`] when the text is empty or has a
    /// character other than an ASCII letter, a digit or `-`.
    pub fn new(project_id: impl Into<String>) -> Result<Self, AuthError> {
        Self::build(project_id.into(), Keys::firebase_auth())
    }

    /// A verifier with a fixed key set, the text of a JSON Web Key Set. It
    /// never uses the network. It is for tests.
    ///
    /// # Errors
    ///
    /// [`AuthError::InvalidProjectId`] or [`AuthError::KeySet`].
    pub fn with_keys(project_id: impl Into<String>, key_set: &str) -> Result<Self, AuthError> {
        let set = serde_json::from_str(key_set).map_err(|_| AuthError::KeySet)?;
        Self::build(project_id.into(), Keys::fixed(set))
    }

    fn build(project_id: String, keys: Keys) -> Result<Self, AuthError> {
        let allowed = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'-';
        if project_id.is_empty() || !project_id.bytes().all(allowed) {
            return Err(AuthError::InvalidProjectId);
        }
        Ok(Self {
            issuer: format!("https://securetoken.google.com/{project_id}"),
            project_id,
            uids: None,
            emulator: false,
            keys: Arc::new(keys),
        })
    }

    /// Accepts only these user IDs. Without this call, each user of the project
    /// is accepted. With an empty list, no user is accepted.
    #[must_use]
    pub fn allow_uids(mut self, uids: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.uids = Some(uids.into_iter().map(Into::into).collect());
        self
    }

    /// Turns emulator mode on or off. It is off at the start.
    ///
    /// In emulator mode the verifier accepts the unsigned tokens of the
    /// Firebase Auth emulator, so a client can be any user. It still checks
    /// the claims and [`Self::allow_uids`]. Turning the mode on writes a
    /// warning to the standard error stream.
    ///
    /// **The guards know only Cloud Run and App Engine.** On another host (a
    /// virtual machine, Kubernetes and so on), a server with a `demo-` project
    /// ID and `emulator(true)` lets anybody be any user. Turn the mode on only
    /// in the configuration of development.
    ///
    /// # Errors
    ///
    /// With `true`: [`AuthError::EmulatorProject`] when the project ID does not
    /// start with `demo-`, and [`AuthError::EmulatorOnManagedPlatform`] when the
    /// process has a variable that Cloud Run or App Engine sets. `false` is never
    /// an error.
    pub fn emulator(mut self, enabled: bool) -> Result<Self, AuthError> {
        if enabled {
            let demo = self.project_id.strip_prefix("demo-");
            if demo.is_none_or(str::is_empty) {
                return Err(AuthError::EmulatorProject);
            }
            if MANAGED.iter().any(|name| std::env::var_os(name).is_some()) {
                return Err(AuthError::EmulatorOnManagedPlatform);
            }
            eprintln!(
                "weave-firebase: WARNING: Firebase Auth emulator mode is on for {}. \
                 Unsigned tokens are accepted.",
                self.project_id
            );
        }
        self.emulator = enabled;
        Ok(self)
    }

    /// Checks an ID token and returns what it says.
    ///
    /// # Errors
    ///
    /// The reason why the token is refused. Do not send it to the client.
    pub async fn verify(&self, token: &str) -> Result<FirebaseAuthClaims, AuthError> {
        let claims = match unsigned_payload(token) {
            Some(payload) if self.emulator => {
                serde_json::from_slice(&payload).map_err(|_| AuthError::InvalidToken)?
            }
            _ => self.signed_claims(token).await?,
        };
        self.check(claims)
    }

    /// The claims of a token with a valid `RS256` signature.
    async fn signed_claims(&self, token: &str) -> Result<Claims, AuthError> {
        let header = decode_header(token).map_err(|_| AuthError::InvalidToken)?;
        if header.alg != Algorithm::RS256 {
            return Err(AuthError::InvalidToken);
        }
        let kid = header.kid.ok_or(AuthError::MissingKey)?;
        let jwk = self.keys.find(&kid).await.ok_or(AuthError::MissingKey)?;
        let key = DecodingKey::from_jwk(&jwk).map_err(|_| AuthError::MissingKey)?;

        // `check` does the claims, for the signed and the unsigned tokens.
        let mut validation = Validation::new(Algorithm::RS256);
        validation.validate_exp = false;
        validation.validate_aud = false;
        decode::<Claims>(token, &key, &validation)
            .map(|data| data.claims)
            .map_err(|_| AuthError::InvalidToken)
    }

    /// The rules of Firebase for the claims, and the allow list.
    fn check(&self, claims: Claims) -> Result<FirebaseAuthClaims, AuthError> {
        let now = get_current_timestamp();
        let latest = now.saturating_add(LEEWAY);
        if claims.iss != self.issuer
            || claims.aud != self.project_id
            || claims.exp.saturating_add(LEEWAY) <= now
            || claims.iat > latest
            || claims.auth_time > latest
            || claims.sub.is_empty()
            || claims.sub.chars().count() > MAX_UID
        {
            return Err(AuthError::InvalidToken);
        }
        if let Some(uids) = &self.uids
            && !uids.contains(&claims.sub)
        {
            return Err(AuthError::ForbiddenUid);
        }
        Ok(FirebaseAuthClaims {
            uid: claims.sub,
            email: claims.email,
            email_verified: claims.email_verified,
            name: claims.name,
            picture: claims.picture,
        })
    }

    /// Makes each route of `router` ask for a valid ID token in the header
    /// `Authorization: Bearer <token>`. Give the result to `App::merge`.
    ///
    /// A missing or bad token gets the status 401, and a user outside
    /// [`Self::allow_uids`] gets 403, both with an empty body. The reason goes
    /// to the standard error stream. A handler of a protected route reads the
    /// claims with `Extension<FirebaseAuthClaims>`.
    ///
    /// Protect API routes, not pages: the browser cannot send a header when it
    /// opens a page.
    ///
    /// Only the routes that `router` has now are protected. Its
    /// `Router::fallback`, and a route that is added to the result, are **not**.
    ///
    /// # Panics
    ///
    /// When `router` has no route. That is the rule of `Router::route_layer`.
    pub fn protect(&self, router: Router) -> Router {
        router.route_layer(from_fn_with_state(self.clone(), require_user))
    }
}

/// The payload of a token with `alg` `none` and an empty signature.
fn unsigned_payload(token: &str) -> Option<Vec<u8>> {
    #[derive(Deserialize)]
    struct Header {
        alg: String,
    }
    let mut parts = token.split('.');
    let (header, payload) = (parts.next()?, parts.next()?);
    if parts.next() != Some("") || parts.next().is_some() {
        return None;
    }
    let header: Header = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(header).ok()?).ok()?;
    if header.alg != "none" {
        return None;
    }
    URL_SAFE_NO_PAD.decode(payload).ok()
}

async fn require_user(
    State(auth): State<FirebaseAuth>,
    mut request: Request,
    next: Next,
) -> Response {
    let token = request
        .headers()
        .get(AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split_once(' '))
        .filter(|(scheme, token)| scheme.eq_ignore_ascii_case("bearer") && !token.is_empty())
        .map(|(_, token)| token.to_owned());
    let result = match token {
        Some(token) => auth.verify(&token).await,
        None => Err(AuthError::MissingHeader),
    };
    match result {
        Ok(claims) => {
            request.extensions_mut().insert(claims);
            next.run(request).await
        }
        Err(error) => refuse(&request, error),
    }
}

/// The answer to a refused request. The body is empty. The log has the pattern
/// of the route, not the path: a path can hold an address or a token.
fn refuse(request: &Request, error: AuthError) -> Response {
    let route = request
        .extensions()
        .get::<MatchedPath>()
        .map_or("(no route)", MatchedPath::as_str);
    eprintln!(
        "weave-firebase: Firebase Auth refused {} {route}: {error}",
        request.method()
    );
    match error {
        AuthError::ForbiddenUid => StatusCode::FORBIDDEN,
        _ => StatusCode::UNAUTHORIZED,
    }
    .into_response()
}

#[cfg(test)]
mod tests {
    use super::FirebaseAuth;

    #[test]
    fn a_new_verifier_asks_google_for_the_keys_of_firebase_auth() {
        let auth = FirebaseAuth::new("demo-weave").expect("verifier");
        assert_eq!(
            auth.keys.url(),
            "https://www.googleapis.com/service_accounts/v1/jwk/securetoken@system.gserviceaccount.com"
        );
    }
}
