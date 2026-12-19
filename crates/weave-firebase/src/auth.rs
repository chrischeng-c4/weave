//! Server-side verification of Firebase Auth ID tokens.

use std::fmt;

use axum::Router;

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
    /// Emulator mode does not turn on where Cloud Run runs the process.
    EmulatorOnCloudRun,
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
            Self::EmulatorOnCloudRun => "emulator mode does not turn on where Cloud Run runs",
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

/// The verifier of Firebase Auth ID tokens for one Firebase project.
#[derive(Clone)]
pub struct FirebaseAuth {}

impl FirebaseAuth {
    /// Not written yet.
    ///
    /// # Errors
    ///
    /// Not written yet.
    pub fn new(_project_id: impl Into<String>) -> Result<Self, AuthError> {
        Ok(Self {})
    }

    /// Not written yet.
    ///
    /// # Errors
    ///
    /// Not written yet.
    pub fn with_keys(_project_id: impl Into<String>, _key_set: &str) -> Result<Self, AuthError> {
        Ok(Self {})
    }

    /// Not written yet.
    #[must_use]
    pub fn allow_uids(self, _uids: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self
    }

    /// Not written yet.
    ///
    /// # Errors
    ///
    /// Not written yet.
    pub fn emulator(self, _enabled: bool) -> Result<Self, AuthError> {
        Ok(self)
    }

    /// Not written yet.
    ///
    /// # Errors
    ///
    /// Not written yet.
    pub async fn verify(&self, _token: &str) -> Result<FirebaseAuthClaims, AuthError> {
        Err(AuthError::InvalidToken)
    }

    /// Not written yet.
    pub fn protect(&self, router: Router) -> Router {
        router
    }
}
