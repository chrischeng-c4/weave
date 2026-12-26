# ADR 0006: form actions and a check of the origin

Status: accepted (2026-12-12)

## Context

A page could only answer GET. A form needed an axum route that the app wrote by hand.
There was no app state, no cookie interface and no middleware interface.
A POST that a page accepts must also be safe: another site can make a browser post a form to it.

## Decisions

1. **The action sits beside the page.** A route file can have `pub async fn action`. The page and the action share one URL, so a form needs no `action` attribute, and the page can show the form again with its errors.
2. **`weave-build` finds the action with `syn`.** It sees `pub async fn action` and `pub use … action`. An action with `#[cfg]` is an error, because the generated code calls it on every build.
3. **Only `application/x-www-form-urlencoded`.** It is what a form without a file sends. JSON and `multipart/form-data` come with the server functions and uploads.
   Amended 2026-12-19: an action also takes `multipart/form-data` ([ADR 0016](0016-file-uploads.md)).
4. **A redirect of an action is always 303.** A browser sends the post again after 308 and 307.
5. **A view of an action has `no-store`.** The answer to a post is for one user at one time.
6. **A check of the origin in place of a token.** The server follows the rules of the cross-origin protection of Go 1.25:
   - `Origin` is compared with the trusted origins (the origin of `Site` and `Security::trust_origin`), then `Sec-Fetch-Site`, then the `Host` header.
   - Without `Origin`, `Sec-Fetch-Site` must be `same-origin` or `none`.
   - A request with neither header does not come from a browser, so it is allowed.
   - A header that cannot be read is refused.
7. **`Security::none()` keeps the check on.** The check is not a header. Only `no_origin_check()` turns it off.
8. **The check covers actions, not the routes of `App::merge`.** Those routes are axum routes that the app owns. (Note of 2026-12-26: the routes of `App::api` get the same check for each method but GET, HEAD and OPTIONS: [ADR 0037](0037-small-backend.md).)
9. **State and extensions in an `Arc`.** The server copies a `PageRequest` when it answers, and the copy must not copy the data.
10. **A strict cookie encoding.** A value keeps only the unreserved characters. The encoding of a URL leaves `;`, `,` and `%`, and an attacker could add an attribute with them.

Added 2026-12-27: a post that is too large is read to a bound and thrown away before the 413, so that a browser that still sends gets the answer. A post declared larger than the bound is not read ([ADR 0038](0038-refused-request-bodies.md)). A post from another site is not read.

## Alternatives

- **A CSRF token in a form field.** It needs a session or a signed cookie, and every form must carry it. The check of the origin needs no state. A token also protects a browser that sends no `Origin`.
- **`SameSite=Lax` cookies only.** Weave has no session cookie, but an app can have one, and `SameSite` does not cover a form of the same site on another origin (a sibling subdomain).
- **A separate file for the action.** The page and its action would share a URL by a naming rule, and `weave-build` would need two files for one route.
- **A macro `#[action]`.** The function name is enough. A macro adds a second place to learn.

## Consequences

- An older browser (for example Firefox before 90 or Safari before 16.4) sends no `Sec-Fetch-Site`. It still sends `Origin` on a POST, so the check uses `Origin` and `Host`.
- A proxy that changes `Host` makes a same-site post look cross-site when the browser sends no `Sec-Fetch-Site`. The app must call `trust_origin` with its public origin.
- `Sec-Fetch-Site: same-site` is refused. A post from a sibling subdomain needs `trust_origin`.
- A non-browser client with no headers is allowed. It has no cookies of a user to misuse, but an action must still check who the user is when the data is private.
- A cookie is not signed or encrypted. A session needs more work.
- A route file with an unrelated `pub async fn action` does not compile any more.
- Tests use no network. A browser check was done by hand, in Chromium only. Safari and Firefox, a proxy that changes `Host`, and real HTTP/2 requests were not checked.
