# ADR 0020: signed cookies and sessions

Status: accepted (2026-12-20, [issue 103](https://github.com/chrischeng-c4/weave/issues/103))

## Context

A cookie of [ADR 0006](0006-forms-and-origin-check.md) is not signed: the client can write any value. An app that signs a user in had to bring its own format, its own keys and its own cache headers.

## Decisions

### What an app writes

```rust
#[derive(Serialize, Deserialize)]
struct Login {
    user: String,
}

// main.rs
let key = SigningKey::from_env("APP_KEY")?; // base64, at least 32 bytes
let sessions = Sessions::new(key).max_age(Duration::from_secs(7 * 24 * 3600));
let app = app().sessions(sessions);

// the action, after it checked the password
PageResult::Redirect("/".into()).cookie(request.start_session(&Login { user })?)
// a page or a server function
let login: Option<Login> = request.session();
// the action that signs out
PageResult::Redirect("/".into()).cookie(request.end_session())
```

1. **The value is in the cookie.** There is no store on the server, so it works with more than one server. The value is signed with HMAC-SHA256 and **not encrypted**: the user can read it. A store on the server is the app's own: it keeps an ID in the session.
2. **`Sessions` is the one place with the keys and the settings.** It is cheap to clone and works with a `HeaderMap`, so a route of `App::merge` (for example an event stream) and a middleware use the same check: `sessions.read::<T>(&headers)`, `start(&value)`, `end()`. The functions of `PageRequest` call it.
3. **A signed cookie of the app.** `request.sign(cookie)` gives the cookie with a signed value, and `request.signed_cookie(name)` gives the value back. `Sessions` has the same functions. The signature covers the name, so a value cannot move to another cookie. **It does not cover the path or the other attributes.** A name with `__Host-`, for example `__Host-cart`, is possible: the cookie then has `Secure` and `Path=/`, and `sign` returns an error when it does not, because the browser would drop it.

### The format

4. The value of the cookie is `v1.<expiry>.<value>.<signature>`. `<expiry>` is a time in seconds since 1970. `<value>` and `<signature>` are base64 of the URL alphabet without padding. The value of a session is the JSON of the Rust value.
5. **The signature covers each part with its length.** The input is these five fields, each as its length (8 bytes, big-endian) and then its bytes: `weave-signed-v1`, the purpose (`session` or `cookie`), the name of the cookie, the text of the expiry, the value. So bytes cannot move from one field to the next, a session is not a signed cookie, and a cookie of another name is not this one. A test holds a known answer that was computed outside this code.
6. **The order of the check,** for each cookie of the name. The length of the cookie value is at most 4096 bytes. Then the signature, with the constant-time check of the `hmac` crate, with each key. The expiry is read only after the signature is right. Then the value is read.
7. **`Max-Age` has the same life as the signature.** A session lives 7 days from its start, or `Sessions::max_age`. It does not slide: an app that wants that starts the session again. A signed cookie uses its own `max_age`, or the one of `Sessions`. A cookie is valid before its expiry, not at it and not after it.
8. **A failure is silent.** A wrong signature, an expired value, a text that is not valid, or a value that does not fit the type reads as `None`. The app treats it as signed out. The reason is not sent to the client.
9. **`start_session` can fail:** when `App::sessions` was not called, when the value cannot be written as JSON, when the clock is before 1970, when the name is not valid, and when the `set-cookie` value is longer than 4096 bytes. `sign` fails for the same reasons, except JSON.

### The cookie of the session

10. **The name is `__Host-session`,** so a subdomain cannot set it. The browser asks for `Secure`, `Path=/` and no `Domain` with that prefix. It is `HttpOnly` and `SameSite=Lax`, as each cookie of weave.
11. **`Sessions::name("admin")` gives `__Host-admin`,** for two apps on one host. A name that already starts with `__Host-` is not prefixed again.
12. **`Sessions::not_secure()` is for development on plain HTTP:** no `Secure` and no prefix.
13. **Chromium keeps a `Secure` `__Host-` cookie on plain HTTP for `localhost` and `127.0.0.1`.** Checked on 2026-12-20 with headless Google Chrome 159: a response of a local server set the cookie, and the next request on both hosts had it. A `__Host-` cookie without `Secure` was not kept. So development on these hosts needs no `not_secure()` with Chromium. Safari and Firefox were not checked. Later, Firefox and Safari were measured too ([ADR 0029](0029-browser-qualification.md)): Safari 27.2 did not keep the cookie in a session of safaridriver.
14. **Several cookies of the name:** the first one that is valid counts: a right signature, not expired, and for a session a value that fits the type. An expired or wrong cookie does not hide a later one. This holds for a signed cookie too.

### Keys

15. `SigningKey::from_base64` and `from_env` take the standard base64 alphabet, with or without padding, and refuse fewer than 32 bytes. White space at the ends is ignored. An error names the variable, never the value. `Debug` of a key and of `Sessions` hides the key.
16. `Sessions::also_accept(old_key)` reads cookies of an old key. New ones use the key of `Sessions::new`.
17. `SigningKey::random()` is for tests and development: the sessions end when the server stops.

### The cache

18. **A page that can belong to one user is not kept.** With `App::sessions`, the response of a page has `cache-control: no-store`, unless a page function sets `cache-control` itself, when one of these is true:
    - the request carries the session cookie, valid or not;
    - the request carries a cookie whose value has the form of a signed value: `v1.`, digits and `.`;
    - the response sets the session cookie, or a cookie with a value of that form.

    This holds for a view, a streamed page, a redirect, the 404 page and the error page. It does not need to know whether the page read the cookie, so it also holds for a late part. The check looks only at the form, so it costs little, and a cookie of other software with that form has the same effect. Another cookie changes nothing. Without `App::sessions` nothing changes. Static files and the browser package keep their headers. The routes of `App::merge` set their own headers.
19. When a page sets such a cookie and answers "not found", the 404 page does not undo this: the response has `no-store` unless the page that set the cookie has its own `cache-control`.

### Dependencies

20. `hmac` for the signature and `getrandom` for a random key, only with the feature `ssr`. Weave writes no HMAC, no comparison and no random numbers of its own. Both were in `Cargo.lock` before.

## What an app must do

- **Check who the user is before `start_session`.** Weave does not check passwords.
- **A copy of the cookie works until it expires,** also after the user signs out. An app that must end a session at once keeps an ID in the session and looks it up.
- **Do not put a secret in a session.** The user can read it.
- **Look up the rights of a user** after they change. Do not trust an old session.
- **A GET must not change data.** `SameSite=Lax` sends the cookie with a link from another site. The check of the origin covers actions, server functions and the routes of `App::api` ([ADR 0037](0037-small-backend.md)), not the routes of `App::merge`.
- **Change the type with care.** An old value can fit a new type, for example when a field was removed. To end all sessions, change the key without `also_accept`, or the name.
- **Give each app its own key.** Two apps with one key and one cookie name accept each other's sessions.
- **Know that another subdomain can set a cookie without the `__Host-` prefix.** It cannot make a signature, but it can give the user an older or another valid value of the same name, for example one that the server signed for the attacker. A name with `__Host-` prevents this, also for a signed cookie. The session has the prefix already, unless `not_secure` is on.
- **Do not rely on the path of a signed cookie.** The signature does not cover it.
- A server function can read a session but cannot start or end one: use an action.

How to make a key, where to keep it and how to change it is in [operations](../operations/README.md#the-key-of-the-sessions).

## Alternatives

- **A store on the server.** It can end a session at once, but needs a database that all servers share. An app can build it on top of a session.
- **Encryption.** A value that must stay secret belongs on the server.
- **A sliding expiry.** It would send `set-cookie` with each answer, also with a public page and a static file.
- **`Vary: Cookie` in place of `no-store`.** A shared cache that ignores it would show the page of one user to another.
- **`no-store` only when the page read the session.** The answer is on its way when a late part reads it.

## Consequences

- `weave` has the new items `Sessions`, `SigningKey`, `KeyError` and `SessionError`, `App::sessions`, and on `PageRequest` `session`, `start_session`, `end_session`, `sign` and `signed_cookie`.
- `end_session` without `App::sessions` removes `__Host-session` and writes a line to the standard error stream.
- The clock of the server decides. A clock that jumps back makes an old cookie valid for that time again. Servers that share a key need clocks that agree.
- A page that a signed-in user sees is not in the back/forward cache of the browser in the usual case, and no shared cache keeps it.

Not in this work: a store on the server, encryption, sliding expiry, sign-in with a provider, and CSRF tokens (the check of the origin of [ADR 0006](0006-forms-and-origin-check.md) stays).
