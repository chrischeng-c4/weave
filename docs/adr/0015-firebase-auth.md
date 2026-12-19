# ADR 0015: Firebase Auth ID tokens on the server

Status: accepted (2026-12-19)

## Context

An app signs its users in with Firebase Auth. Its server must check the ID token that the browser sends.
The Firebase Admin SDK does not exist for Rust, so the server follows the rules for
[a third-party JWT library](https://firebase.google.com/docs/auth/admin/verify-id-tokens).

The Auth emulator issues [unsigned tokens](https://firebase.google.com/docs/emulator-suite/connect_auth).
A server that accepts them accepts each user ID that a client writes.

## Decisions

1. **In `weave-firebase`, on API routes.** `FirebaseAuth::protect` works like `AppCheck::protect`.
   The token comes in `Authorization: Bearer <token>`.
2. **The algorithm is `RS256` and the `kid` is known.** Every other algorithm is refused.
3. **The claims.**

   | Claim | Rule of Firebase | Rule of this crate |
   |---|---|---|
   | `aud` | The project ID. | The same, as one string. A list is refused. |
   | `iss` | `https://securetoken.google.com/<project ID>` | The same, as one string. |
   | `exp` | In the future. | Required, with 60 seconds for a difference of clocks. |
   | `iat` | In the past. | Required, with the same 60 seconds. |
   | `auth_time` | In the past. | Required, with the same 60 seconds. |
   | `sub` | A non-empty string, the user ID. | 1 to 128 characters. |

4. **`sub` has at most 128 characters.** The page about tokens names no length.
   [A user ID has 1 to 128 characters](https://firebase.google.com/docs/auth/admin/manage-users), so a longer `sub` is not a user ID.
5. **The keys.** The page names the keys as X.509 certificates. This crate reads the same keys of the same service account as a JSON Web Key Set:
   `https://www.googleapis.com/service_accounts/v1/jwk/securetoken@system.gserviceaccount.com`.
6. **The cache of the keys.** The keys stay fresh for the `max-age` of `Cache-Control`, from 5 minutes to 6 hours, and for 1 hour without it.
   An unknown `kid` starts a request, but not more than one in a minute.
7. **Old keys have a limit.** When the key server cannot be reached, a known key stays usable until 24 hours after it came. Then each token is refused.
   A key that Google removes cannot stay in use for ever. App Check keeps its own rule ([ADR 0003](0003-firebase-crate.md)).
8. **A request for the keys finishes when its caller goes away.** A client that closes the connection does not stop it.
9. **Emulator mode has two guards, and both must pass.** `FirebaseAuth::emulator(true)` returns an error when:
   - the project ID does not start with `demo-`, or
   - the process runs on Cloud Run: one of `K_SERVICE`, `K_REVISION`, `K_CONFIGURATION`, `CLOUD_RUN_JOB`, `CLOUD_RUN_EXECUTION`,
     `CLOUD_RUN_WORKER_POOL` or `CLOUD_RUN_REVISION` [is set](https://docs.cloud.google.com/run/docs/container-contract).

   A `demo-` project [has no real resources](https://firebase.google.com/docs/emulator-suite/connect_auth), so it has no real users to imitate.
   The second guard covers a service in production that has such an ID by mistake.
   The mode is off by default. When it turns on, the server says so on standard error.
10. **The check fails closed and says little.** A missing or bad token gives 401, and a user ID outside `allow_uids` gives 403, both with an empty body.
    The log has the method, the pattern of the route and the reason. It has no token, no claim and no path of the request.

## Alternatives

- **A guard by project ID only.** It does not stop a production service that uses a `demo-` ID by mistake.
- **A guard by the environment only.** It knows Cloud Run and no other host.
- **A Cargo feature for the emulator.** Features of one build are joined, so a test dependency could turn it on in a release.
- **An environment variable such as `FIREBASE_AUTH_EMULATOR_HOST`**, as the Admin SDK has. A variable that stays in a deployment turns the check off with no change of the code.
- **Ask Firebase for each token.** It finds a revoked token, but needs a service account and one request for each request.

## Consequences

- **A revoked token is accepted until it expires**, at most one hour. A disabled or deleted user keeps access for that time.
- The guards do not know every host. A server on another host, with a `demo-` ID and `emulator(true)`, accepts unsigned tokens.
  Take the value of `emulator` from the configuration of development only.
- Sign-in in the browser and session cookies are not done.
- The path with a real token has no automatic test: it needs a Firebase project. The tests sign tokens with a key that they make when they run.
