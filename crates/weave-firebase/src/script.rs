//! The script that loads the Firebase SDK in the browser.

use std::fmt::Write as _;

use serde::Serialize;
use weave_view::{View, el};

use crate::config::{AppCheckProvider, Consent, Firebase};

/// The version of the Firebase SDK that the script loads at the start.
pub const SDK_VERSION: &str = "13.4.0";

impl Firebase {
    /// The `<script type="module">` that starts Firebase in the browser. Put
    /// it at the end of `<body>` in the root layout, or inside `<Head>`.
    ///
    /// The script loads the SDK from `www.gstatic.com`. It sets
    /// `window.__weaveFirebase` with two functions: `token()` gives a promise
    /// of the App Check token, and `consent(granted)` changes the consent
    /// state of Analytics. `consent` takes `true`, `false` or the object that
    /// `setConsent` of the SDK takes.
    ///
    /// When the SDK version is not made of digits and `.`, the result is an
    /// empty view, and the reason goes to the standard error stream.
    pub fn script(&self) -> View {
        match self.source() {
            Some(source) => el("script").attr("type", "module").child(source).into(),
            None => {
                eprintln!(
                    "weave-firebase: the SDK version {:?} is not a version; no script",
                    self.sdk_version
                );
                View::Empty
            }
        }
    }

    /// The JavaScript text. Every value from the app goes through [`json`].
    fn source(&self) -> Option<String> {
        let version = &self.sdk_version;
        let is_version = version
            .split('.')
            .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()));
        if !is_version {
            return None;
        }
        let base = format!("https://www.gstatic.com/firebasejs/{version}/firebase-");
        let mut js = format!("import{{initializeApp}}from\"{base}app.js\";");
        if self.app_check.is_some() {
            let _ = write!(
                js,
                "import{{initializeAppCheck,ReCaptchaEnterpriseProvider,ReCaptchaV3Provider,getToken}}from\"{base}app-check.js\";"
            );
        }
        if self.analytics.is_some() {
            let _ = write!(
                js,
                "import{{getAnalytics,isSupported,setConsent}}from\"{base}analytics.js\";"
            );
        }
        let _ = write!(
            js,
            "const app=initializeApp({});\
             const api={{token:()=>Promise.reject(new Error(\"App Check is off\")),consent:()=>{{}}}};\
             window.__weaveFirebase=api;",
            json(&self.config)
        );
        if let Some(provider) = &self.app_check {
            if self.debug {
                js.push_str("self.FIREBASE_APPCHECK_DEBUG_TOKEN=true;");
            }
            let (class, key) = match provider {
                AppCheckProvider::RecaptchaEnterprise(key) => ("ReCaptchaEnterpriseProvider", key),
                AppCheckProvider::RecaptchaV3(key) => ("ReCaptchaV3Provider", key),
            };
            let _ = write!(
                js,
                "const appCheck=initializeAppCheck(app,{{provider:new {class}({}),isTokenAutoRefreshEnabled:true}});\
                 api.token=()=>getToken(appCheck,false).then(result=>result.token);",
                json(key)
            );
        }
        if let Some(analytics) = &self.analytics {
            js.push_str(
                "const state=granted=>{const value=granted?\"granted\":\"denied\";\
                 return{analytics_storage:value,ad_storage:value,ad_user_data:value,ad_personalization:value}};",
            );
            if analytics.consent == Consent::Denied {
                js.push_str("setConsent(state(false));");
            }
            js.push_str(
                "api.consent=value=>setConsent(typeof value===\"object\"?value:state(value));\
                 isSupported().then(ok=>{if(ok)getAnalytics(app)});",
            );
        }
        Some(js)
    }
}

/// A value as JSON for the inside of a `<script>`. `<` is written as
/// `<`, so no text of the app can close the script or open a comment.
fn json(value: &impl Serialize) -> String {
    serde_json::to_string(value)
        .unwrap_or_else(|_| "null".to_owned())
        .replace('<', "\\u003c")
}

#[cfg(test)]
mod tests {
    use super::json;

    #[test]
    fn script_json_escapes_markup_and_falls_back_when_a_key_cannot_be_encoded() {
        let value = std::collections::BTreeMap::from([((1, 2), "pair")]);
        assert_eq!(json(&value), "null");
        let text = "</script><!--";
        let encoded = json(&text);
        assert!(!encoded.contains('<'));
        assert_eq!(serde_json::from_str::<String>(&encoded).unwrap(), text);
    }
}
