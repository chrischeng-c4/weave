//! The settings of Firebase for one app.

use serde::Serialize;

use crate::script::SDK_VERSION;

/// The name of the request header that holds the App Check token. Both halves
/// of an app use it: the island sends it, and the server reads it.
pub const HEADER: &str = "x-firebase-appcheck";

/// The Firebase configuration of a web app, from the Firebase console.
///
/// These values are public: the browser gets them. They are not secrets.
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FirebaseConfig {
    /// `apiKey`.
    pub api_key: String,
    /// `projectId`.
    pub project_id: String,
    /// `appId`.
    pub app_id: String,
    /// `measurementId`, for Google Analytics.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub measurement_id: Option<String>,
    /// `authDomain`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auth_domain: Option<String>,
    /// `storageBucket`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub storage_bucket: Option<String>,
    /// `messagingSenderId`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub messaging_sender_id: Option<String>,
}

/// The consent state that Google Analytics starts with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Consent {
    /// Analytics may store data. Firebase starts this way.
    #[default]
    Granted,
    /// Analytics may not store data until the page calls
    /// `window.__weaveFirebase.consent(true)`.
    Denied,
}

/// The settings of Google Analytics.
#[derive(Clone, Copy, Debug, Default)]
pub struct Analytics {
    pub(crate) consent: Consent,
}

impl Analytics {
    /// Analytics with the consent state [`Consent::Granted`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the consent state at the start of each page.
    #[must_use]
    pub fn consent(mut self, consent: Consent) -> Self {
        self.consent = consent;
        self
    }
}

/// How the browser proves to App Check that it runs the real app.
#[derive(Clone, Debug)]
pub enum AppCheckProvider {
    /// reCAPTCHA Enterprise, with the site key. Firebase recommends it.
    RecaptchaEnterprise(String),
    /// reCAPTCHA v3, with the site key.
    RecaptchaV3(String),
}

/// Firebase for one app. Build it once, and put [`Firebase::script`] in the
/// root layout.
#[derive(Clone, Debug)]
pub struct Firebase {
    pub(crate) config: FirebaseConfig,
    pub(crate) analytics: Option<Analytics>,
    pub(crate) app_check: Option<AppCheckProvider>,
    pub(crate) debug: bool,
    pub(crate) sdk_version: String,
}

impl Firebase {
    /// Firebase without a product. The script only starts the Firebase app.
    pub fn new(config: FirebaseConfig) -> Self {
        Self {
            config,
            analytics: None,
            app_check: None,
            debug: false,
            sdk_version: SDK_VERSION.to_owned(),
        }
    }

    /// Turns on Google Analytics. Each page load sends one page view.
    #[must_use]
    pub fn analytics(mut self, analytics: Analytics) -> Self {
        self.analytics = Some(analytics);
        self
    }

    /// Turns on App Check in the browser.
    #[must_use]
    pub fn app_check(mut self, provider: AppCheckProvider) -> Self {
        self.app_check = Some(provider);
        self
    }

    /// Turns the debug provider of App Check on or off. Use it only on your
    /// own machine: the browser writes a debug token to its console, and you
    /// register that token in the Firebase console. This crate does not take
    /// the token, so the token is never in the HTML.
    #[must_use]
    pub fn app_check_debug(mut self, on: bool) -> Self {
        self.debug = on;
        self
    }

    /// Sets the version of the Firebase SDK, for example `13.4.0`. The
    /// version at the start is [`SDK_VERSION`].
    #[must_use]
    pub fn sdk_version(mut self, version: &str) -> Self {
        version.clone_into(&mut self.sdk_version);
        self
    }
}
