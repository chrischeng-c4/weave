//! The check of an App Check token on the server.

use std::fmt;
use std::sync::Arc;

use jsonwebtoken::errors::ErrorKind;
use jsonwebtoken::{Algorithm, DecodingKey, Validation, decode, decode_header};
use serde::Deserialize;

use crate::keys::Keys;

/// Why a token, or a setting of [`AppCheck`], is refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum AppCheckError {
    /// The project number is not made of digits.
    ProjectNumber,
    /// The text of the key set is not a JSON Web Key Set.
    KeySet,
    /// The token is not a JSON Web Token.
    Malformed,
    /// The header `alg` is not `RS256`.
    Algorithm,
    /// The header `typ` is not `JWT`.
    Type,
    /// No key of App Check has the `kid` of the token, or no key is known.
    UnknownKey,
    /// The signature does not match the token.
    Signature,
    /// The token is past its `exp`.
    Expired,
    /// The claim `iss` is not App Check for this project.
    Issuer,
    /// The claim `aud` does not hold this project.
    Audience,
    /// The app of the token is not in the allow list.
    AppNotAllowed,
    /// A claim is missing or has the wrong form.
    Claims,
}

impl fmt::Display for AppCheckError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::ProjectNumber => "the project number is not made of digits",
            Self::KeySet => "the key set is not a JSON Web Key Set",
            Self::Malformed => "the token is not a JSON Web Token",
            Self::Algorithm => "the algorithm of the token is not RS256",
            Self::Type => "the type of the token is not JWT",
            Self::UnknownKey => "no key of App Check matches the token",
            Self::Signature => "the signature does not match the token",
            Self::Expired => "the token is expired",
            Self::Issuer => "the issuer is not App Check for this project",
            Self::Audience => "the audience does not hold this project",
            Self::AppNotAllowed => "the app of the token is not allowed",
            Self::Claims => "a claim of the token is missing or wrong",
        })
    }
}

impl std::error::Error for AppCheckError {}

/// What a valid App Check token says. A protected route finds it in the
/// request extensions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppCheckClaims {
    /// The Firebase app ID that the token is for: the claim `sub`.
    pub app_id: String,
}

/// The claims that this crate reads. `jsonwebtoken` checks the others.
#[derive(Deserialize)]
struct Claims {
    sub: String,
}

/// The verifier of App Check tokens for one Firebase project.
///
/// It checks the signature and the claims of a token. It does not use up the
/// token, so a token can be sent again until it expires.
///
/// When the public keys are old, a check waits for the new ones, at most until
/// 2 seconds after the request for them started. Then it uses the old keys,
/// up to 24 hours after they came. On a platform that limits the CPU after
/// a response, a slow request for the keys can stay unfinished.
#[derive(Clone)]
pub struct AppCheck {
    issuer: String,
    audience: String,
    apps: Option<Arc<[String]>>,
    keys: Arc<Keys>,
}

impl AppCheck {
    /// A verifier that gets the public keys of App Check from Google. The
    /// first check of a token makes the request.
    ///
    /// `project_number` is the number of the Firebase project, not its ID.
    ///
    /// # Errors
    ///
    /// [`AppCheckError::ProjectNumber`] when the text is not made of digits.
    pub fn new(project_number: &str) -> Result<Self, AppCheckError> {
        Self::build(project_number, Keys::remote())
    }

    /// A verifier with a fixed key set, the text of a JSON Web Key Set. It
    /// never uses the network. It is for tests.
    ///
    /// # Errors
    ///
    /// [`AppCheckError::ProjectNumber`] or [`AppCheckError::KeySet`].
    pub fn with_keys(project_number: &str, key_set: &str) -> Result<Self, AppCheckError> {
        let set = serde_json::from_str(key_set).map_err(|_| AppCheckError::KeySet)?;
        Self::build(project_number, Keys::fixed(set))
    }

    fn build(project_number: &str, keys: Keys) -> Result<Self, AppCheckError> {
        if project_number.is_empty() || !project_number.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(AppCheckError::ProjectNumber);
        }
        Ok(Self {
            issuer: format!("https://firebaseappcheck.googleapis.com/{project_number}"),
            audience: format!("projects/{project_number}"),
            apps: None,
            keys: Arc::new(keys),
        })
    }

    /// Accepts only the tokens of these Firebase app IDs. Without this call,
    /// each app of the project is accepted.
    #[must_use]
    pub fn allow_apps(mut self, app_ids: &[&str]) -> Self {
        self.apps = Some(app_ids.iter().map(|id| (*id).to_owned()).collect());
        self
    }

    /// Checks a token. The result holds the app ID of the token.
    ///
    /// # Errors
    ///
    /// The reason why the token is refused. Do not send it to the client.
    pub async fn verify(&self, token: &str) -> Result<AppCheckClaims, AppCheckError> {
        let header = decode_header(token).map_err(|_| AppCheckError::Malformed)?;
        if header.alg != Algorithm::RS256 {
            return Err(AppCheckError::Algorithm);
        }
        if header.typ.as_deref() != Some("JWT") {
            return Err(AppCheckError::Type);
        }
        let kid = header.kid.ok_or(AppCheckError::UnknownKey)?;
        let jwk = self
            .keys
            .find(&kid)
            .await
            .ok_or(AppCheckError::UnknownKey)?;
        let key = DecodingKey::from_jwk(&jwk).map_err(|_| AppCheckError::UnknownKey)?;

        let mut validation = Validation::new(Algorithm::RS256);
        validation.set_issuer(&[&self.issuer]);
        validation.set_audience(&[&self.audience]);
        validation.set_required_spec_claims(&["exp", "iss", "aud", "sub"]);
        let data =
            decode::<Claims>(token, &key, &validation).map_err(|error| match error.kind() {
                ErrorKind::ExpiredSignature => AppCheckError::Expired,
                ErrorKind::InvalidIssuer => AppCheckError::Issuer,
                ErrorKind::InvalidAudience => AppCheckError::Audience,
                ErrorKind::InvalidSignature => AppCheckError::Signature,
                ErrorKind::InvalidAlgorithm => AppCheckError::Algorithm,
                ErrorKind::InvalidToken | ErrorKind::Base64(_) => AppCheckError::Malformed,
                _ => AppCheckError::Claims,
            })?;

        let app_id = data.claims.sub;
        if let Some(apps) = &self.apps
            && !apps.contains(&app_id)
        {
            return Err(AppCheckError::AppNotAllowed);
        }
        Ok(AppCheckClaims { app_id })
    }
}

#[cfg(test)]
mod tests {
    use super::{AppCheck, AppCheckError};

    #[test]
    fn display_messages_are_non_empty_for_all_variants() {
        let all = [
            AppCheckError::ProjectNumber,
            AppCheckError::KeySet,
            AppCheckError::Malformed,
            AppCheckError::Algorithm,
            AppCheckError::Type,
            AppCheckError::UnknownKey,
            AppCheckError::Signature,
            AppCheckError::Expired,
            AppCheckError::Issuer,
            AppCheckError::Audience,
            AppCheckError::AppNotAllowed,
            AppCheckError::Claims,
        ];
        for err in all {
            assert!(!err.to_string().is_empty(), "{err:?}");
        }
    }

    #[test]
    fn constructors_validate_project_number_and_key_set() {
        assert!(AppCheck::new("123456789").is_ok());
        assert_eq!(AppCheck::new("").err(), Some(AppCheckError::ProjectNumber));
        assert_eq!(
            AppCheck::new("123abc").err(),
            Some(AppCheckError::ProjectNumber)
        );
        assert_eq!(
            AppCheck::with_keys("123456789", "not-json").err(),
            Some(AppCheckError::KeySet)
        );
    }
}
