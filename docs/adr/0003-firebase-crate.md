# ADR 0003: Firebase in its own crate

Status: accepted (2026-12-09)

## Context

An app on weave wants Google Analytics and Firebase App Check.
Weave has no script hook: an app puts a `<script>` in a layout or in `Head`.
A page without an island has no script. ADR 0001 says so, and tests hold it.

App Check gives the browser a token, a JSON Web Token that Google signs.
A server must check the token itself. No maintained Rust crate does this check.
The browser opens a page with a plain `GET`. It cannot add a header to that request.

## Decisions

1. **A crate of its own.** `weave-firebase` depends on `weave-view`. The crate `weave` does not depend on it.
   An app without Firebase gets no Firebase code and no new dependency.
2. **The official JavaScript SDK, loaded by a script.** `Firebase::script` gives one `<script type="module">`.
   It imports the SDK from `www.gstatic.com`, at a fixed version, and starts the products that are on.
   The app puts the view in its root layout. A page that does not get the view has no Firebase script.
3. **Values go into the script as JSON.** Each value of the app goes through `serde_json`, and `<` becomes `<`.
   No value can close the script. The SDK version takes only digits and `.`, because it is part of a URL.
4. **One object joins the script and the islands.** The script sets `window.__weaveFirebase` with `token()` and `consent(granted)`.
   An island calls `app_check_token` or `get_with_app_check`. They read that object.
   The functions exist on each target and do nothing on the server, so an island needs no `cfg`.
5. **App Check protects routes of an API, not pages.** `AppCheck::protect` puts a layer on the routes of one axum router.
   The app gives the router to `App::merge`. The token comes in the header `x-firebase-appcheck`, never in a URL.
6. **The check follows the rules of Firebase.** The algorithm is `RS256` and the type is `JWT`.
   The issuer is `https://firebaseappcheck.googleapis.com/<project number>`. The audience holds `projects/<project number>`.
   The token is not expired. The subject is the app ID. An allow list of app IDs is optional.
7. **The check fails closed.** Without a valid token the status is 401. The body gives no reason. The reason goes to the standard error stream.
   Without a key each token is refused.
8. **Only the token decides.** No other request header turns the check on or off. A test sends such headers.
9. **The keys are cached.** The key set comes from `https://firebaseappcheck.googleapis.com/v1/jwks` at the first check and stays for 6 hours.
   A token with an unknown `kid` starts a new request, but not more than one request in a minute.
   When a request fails, the old keys stay in use, for at most 24 hours after they came ([decision 8 of ADR 0015](0015-firebase-auth.md#decisions)). How long a token waits for new keys, and when the server tries again without keys: see decisions 9 and 10 of [ADR 0015](0015-firebase-auth.md).
10. **The debug provider takes no token.** `Firebase::app_check_debug(true)` writes `self.FIREBASE_APPCHECK_DEBUG_TOKEN = true`.
    The browser makes a token and writes it to its console. The crate has no way to put a debug token into the HTML.

## Alternatives

- **Firebase in the crate `weave`, behind a feature.** Each product would add API to the core, and a release of the core for each change of the SDK.
- **Bindings to the SDK in WebAssembly.** The SDK is JavaScript and needs `import`. Bindings need a bundler or a copy of the SDK in the package.
  A module script from the CDN of Google needs neither, and a page without an island still gets Analytics.
- **The Analytics tag `gtag.js` without Firebase.** It gives Analytics, but App Check needs the Firebase app. One script for both is simpler.
- **App Check for pages, with a cookie.** A cookie would carry the token on a page request. It needs a first page without the check, and a rule against cross-site requests. It is a larger design.
- **A check at Google for each request.** The method `verifyAppCheckToken` also uses up the token, so the token cannot be sent again. It needs a service account, an IAM role and one request to Google for each request to the app.

## Consequences

- A token can be sent again until it expires. Replay protection is not done.
- The server needs the network to get the keys. With no network at the first check, each token is refused.
- The app must allow the hosts of Firebase in its content security policy. The README has the list. With `Csp`, weave adds the hash of the script ([ADR 0005](0005-security-headers.md)).
- The SDK version is in the crate. A new version of the SDK needs a new version of the crate, or a call of `Firebase::sdk_version`.
- The path with a real token has no automatic test: it needs a Firebase project. The tests sign tokens with a key that they make when they run.
- `weave-firebase` with the feature `ssr` adds `jsonwebtoken`, `reqwest` and a TLS library to the server.
