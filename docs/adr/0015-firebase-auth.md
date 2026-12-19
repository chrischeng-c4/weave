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
6. **The request for the keys is strict.** It follows no redirect, the addresses of Google are used with HTTPS only, and an answer of more than 64 KiB is refused.
   When the HTTP client cannot be built, each token is refused. App Check uses the same request.
7. **The cache of the keys.** The keys of Firebase Auth stay fresh for the `max-age` of `Cache-Control`, from 5 minutes to 6 hours, and for 1 hour without it.
   The keys of App Check stay fresh for 6 hours, and their `max-age` is not used.
   With usable keys, an unknown `kid` starts a request, but not more than one in a minute.
8. **Old keys have a limit.** When the key server cannot be reached, a known key stays usable until 24 hours after it came. Then each token is refused.
   A key that Google removes cannot stay in use for ever. The limit is the same for App Check ([ADR 0003](0003-firebase-crate.md)); App Check had no limit up to v0.4.0.
   The cost: App Check refuses each token when the key server cannot be reached for more than 24 hours.
9. **A token waits for a new key set.** These rules hold for App Check too.
   - The key set is old, the `kid` is in it and the limit of decision 8 is not reached: a request for the set starts, or the caller joins the one that runs.
     The caller waits at most until 2 seconds after the start of that request.
   - The request succeeds in that time: only the new set counts. A `kid` that is not in it is refused.
   - The request fails or takes longer: the token is checked with the old key. The request runs on in its own task.
   - No request runs and the pause of one minute is not over: the token is checked with the old key at once.
   - The `kid` is not known: the caller waits for the end of the request. Without that wait, a valid token is refused after Google changes its keys.
   - No usable key set (none yet, or past the limit): the caller waits, and without a key the token is refused.
   - A caller without a usable known key waits at most 11 seconds, a little above the time limit of 10 seconds for the request. Then the token is refused.
     This matters when the task of the request makes no progress, for example because its runtime is not driven.
   - A lookup outside a tokio runtime starts no request and does not wait. A usable known key is returned, and an unknown `kid` is refused.
10. **Without a usable key set the next try comes sooner.** The pause is 1 second after the first failed request, then 2, 4, 8, 16, 32 and at most 60 seconds.
    One request runs at a time, so an outage gets at most 6 requests in its first minute and then one in a minute. A successful request starts the count again.
    Each pause starts when the last request ends. The callers that waited for a failed request do not start another one.
    A request starts only when a token needs it: there is no timer.
11. **A request for the keys finishes when its caller goes away.** A client that closes the connection does not stop it.
12. **Emulator mode has two guards, and both must pass.** `FirebaseAuth::emulator(true)` returns an error when:
    - the project ID does not start with `demo-`, or
    - one of these variables is set:
      `K_SERVICE`, `K_REVISION`, `K_CONFIGURATION`, `CLOUD_RUN_JOB`, `CLOUD_RUN_EXECUTION`, `CLOUD_RUN_WORKER_POOL`, `CLOUD_RUN_REVISION`
      ([Cloud Run](https://docs.cloud.google.com/run/docs/container-contract)),
      `GAE_SERVICE` or `GAE_ENV` ([App Engine](https://docs.cloud.google.com/appengine/docs/standard/python3/runtime); the page of the flexible environment names `GAE_SERVICE` only).

    Firebase uses the prefix `demo-` for [demo projects, which have no real resources](https://firebase.google.com/docs/emulator-suite/connect_auth).
    The documentation does not promise that a real project cannot have such an ID. The second guard covers a managed service in production.
    **The guards know only these platforms.** On another host (a virtual machine, Kubernetes and so on), a server with a `demo-` ID and `emulator(true)` lets anybody be any user.
    Kubernetes is not refused (`KUBERNETES_SERVICE_HOST`): that would also stop a development cluster that uses the emulator for good reason.
    The mode is off by default. When it turns on, the server says so on standard error.
13. **The check fails closed and says little.** A missing or bad token gives 401, and a user ID outside `allow_uids` gives 403, both with an empty body.
    The log has the method, the pattern of the route and the reason. It has no token, no claim and no path of the request.

## Alternatives

- **A guard by project ID only.** It does not stop a production service that uses a `demo-` ID by mistake.
- **A guard by the environment only.** It knows only some hosts.
- **A Cargo feature for the emulator.** Features of one build are joined, so a test dependency could turn it on in a release.
- **An environment variable such as `FIREBASE_AUTH_EMULATOR_HOST`**, as the Admin SDK has. A variable that stays in a deployment turns the check off with no change of the code.
- **Ask Firebase for each token.** It finds a revoked token, but needs a service account and one request for each request.

## Consequences

- **A revoked token is accepted until it expires**, at most one hour and 60 seconds. A disabled or deleted user keeps access for that time.
- **Each user of the project is accepted**, also an anonymous user and a user of a tenant. Use `allow_uids` or a check of your own to narrow this.
- Do not give access by `email` alone: check `email_verified` too.
- `protect` covers the routes that the router has at that time. Its `fallback` and the routes that are added later are not protected.
- **An old key set can delay a token by 2 seconds** ([decision 9](#decisions)). A healthy key server answers much sooner.
- **A removed key can still pass when the server cannot get the new set in 2 seconds.** While the key server is slow or cannot be reached, the old keys stay in use.
  `FirebaseAuth` and `AppCheck` never use a set that came 24 hours ago or earlier.
- **Some platforms limit the CPU after a response**, for example Cloud Run with request-based billing.
  A request for the keys that takes less than 2 seconds ends while its callers still wait, so the limit does not stop it.
  A slower request goes on after the responses, and there it can make little or no progress until another request arrives.
  Tokens that arrive more than 2 seconds after its start do not wait, so they are checked with the old set.
  A key server that is always slower than 2 seconds can leave the old set in use until the limit of decision 8, on a server with few requests.
  In that time, a valid token with a new key is refused.
  Where this matters, keep the CPU on after responses (instance-based billing on Cloud Run).
- The guards do not know every host. See decision 12.
  Take the value of `emulator` from the configuration of development only.
- Sign-in in the browser and session cookies are not done.
- The path with a real token has no automatic test: it needs a Firebase project. The tests sign tokens with a key that they make when they run.
