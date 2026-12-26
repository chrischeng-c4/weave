# A small backend below `/api/*`

> **The built-in backend is for small apps.** For a large or complex product, use a backend of its own, and let Weave call it. The pages and islands are still meant for large consoles.

Move when one of these is true:

- Other teams or other clients depend on the API.
- It must be deployed, scaled or restarted apart from the pages.
- Work must survive a restart, run at a time, or go on after the answer. Weave has no queue and no schedule.
- The rules of the business are more code than the pages.
- It needs what Weave leaves out: a database or an ORM, accounts, a queue, scheduled work, work after the answer, OpenAPI, rate limits or WebSocket.

How to move: start the same `Router` in a program of its own, with `axum::serve`, and let the proxy send `/api/` there. The islands do not change. **The rules of `App::api` do not move along:** the new program checks the origin and the login itself, and it sets its own limits. A handler that reads `Extension<T>` of `App::state` or `Extension<Sessions>` needs these layers there too.

This guide is for the person who builds an app with Weave v0.25.0 or later. The reasons are in [ADR 0037](../adr/0037-small-backend.md), section A.

## Which way to use

| You want | Use |
|---|---|
| A form that works without JavaScript, or sets a cookie | A form action ([ADR 0006](../adr/0006-forms-and-origin-check.md)) |
| One call from one island, no other caller | A `#[server]` function ([ADR 0011](../adr/0011-server-functions-and-progressive-forms.md)) |
| Paths that also a script, a desktop app or a phone calls; GET; an event stream | `App::api` |
| Routes with rules of their own: a webhook with a signature, another framework, a login of another kind | `App::merge` |

## The routes

A route is a normal axum route with its complete path, and `App::api` adds the router. Put the types that both sides use into a module that both halves compile.

```rust
// src/api.rs, for the server and the browser
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Note { pub id: u64, pub text: String }

pub async fn add(text: String, cancel: Cancel) -> Result<Note, HttpError> {
    Request::post("/api/notes").json(&text).send(&cancel).await?.json()
}

// src/server.rs, behind the feature `ssr`
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::routing::get;
use axum::{Extension, Json, Router};
use weave::Sessions;

pub fn routes(store: Store) -> Router {
    Router::new().route("/api/notes", get(list).post(create)).with_state(store)
}

async fn create(
    State(store): State<Store>,
    Extension(sessions): Extension<Sessions>,
    headers: HeaderMap,
    Json(text): Json<String>,
) -> Result<Json<Note>, StatusCode> {
    let login: Login = sessions.read(&headers).ok_or(StatusCode::UNAUTHORIZED)?;
    Ok(Json(store.add(&login.user, text)))
}

// src/main.rs
weave::serve(my_app::app().sessions(sessions).api(routes(store))).await
```

- `Json` needs the feature `json` of `axum` in the `Cargo.toml` of the app.
- Each value of `App::state` is there as `Extension<T>`, and the `Sessions` of `App::sessions` as `Extension<Sessions>`. When `App::middleware` puts a value of the same type into the request, the handler gets that one.
- Each request gets a clone of each value of `App::state`. Put large data into an `Arc`.
- An answer sets a [`Cookie`](../../README.md#forms-and-data): `(cookie, Json(value))`, or `(cookie, StatusCode::NO_CONTENT)`. `sessions.start(&login)?` and `sessions.end()` give the cookies of a login. A cookie that cannot be sent gives 500, and the reason goes to the standard error stream.
- Call `App::api` again to add another router. Two routes with the same path and method are an error: axum panics at the start of the server. So does a path of `App::api` that `App::merge` has too with `any(…)` or a `.fallback()`.
- With a [base path](../adr/0010-base-path.md) the routes keep their paths, as the pages do. `weave::http::Request` and `event_source` add the base path.

## What `App::api` does

`App::merge` does none of this.

| Rule | Answer |
|---|---|
| The [check of the origin](../adr/0006-forms-and-origin-check.md) of the form actions, for each method but GET, HEAD and OPTIONS. The handler does not run | 403 |
| `App::timeout`, until the handler gives its answer. It includes the time to read the body. An event stream has no limit after its start | 500 |
| `App::body_limit`, for the extractors that read the whole body, such as `Json`, `Bytes`, `String` and `Form` | 413 |
| A panic is caught. Its text goes only to the standard error stream | 500 |
| `cache-control: no-store`, unless the route sets another | |
| A path below `/api/` that nothing serves | 404 |
| A method that a path of this router does not have, with the header `allow`. A `method_not_allowed_fallback` of the router keeps its own answer | 405 |

These errors are JSON with the fields of `ServerFnError`:

```json
{"status":403,"message":"this request does not come from this site"}
```

In an island, `error.json::<ServerFnError>()` of an `HttpError` reads it.

- **Any other error stays as it is.** The 422 of `Json` is a text of axum. A `StatusCode` has no body. What a handler writes into an error reaches the client, so do not put the text of an internal error there. When an `Extension<T>` is missing, for example `Extension<Sessions>` without `App::sessions`, axum answers 500 with the name of the Rust type. Call each route in a test, so that this does not reach a user.
- Weave writes each 413 that is a plain text again, because it cannot see whether an extractor or the handler made it. Answer with JSON to keep the text of your own.
- One route can have another limit for the body: `post(upload).layer(DefaultBodyLimit::max(bytes))`.
- Before a 413, Weave reads and throws away the rest of the body, at most 20 times `App::body_limit` plus 64 KiB and until `App::timeout`. When the declared length has more than that left, it reads none of it and answers at once ([ADR 0038](../adr/0038-refused-request-bodies.md)). A route limit of its own does not change this bound. A handler that gives 413 itself gets the same, unless it moves the body into a task of its own.
- **A handler that takes the raw `Body` or `Request` has no limit for the size.** It counts the bytes itself.
- A `.fallback()` of the router is not used, also not one of a router in `.nest(…)`: Weave answers an unknown path. What `.nest_service(…)` gets answers all paths below it itself. A file of `public/api/` and a page such as `src/routes/[...path].rs` are not unknown, so they answer first.
- The time limit can stop a handler only at an `.await`. The work of a handler that is stopped can be half done: use one transaction.
- The routes are inside `App::middleware`, the security headers and the compression.
- A static export has no such routes, and says so.

## What your routes must do

- **Check who asks, in each route.** The check of the origin is no login. A client that is not a browser sends no `Origin` and no `Sec-Fetch-Site`, and passes. It has no cookie that somebody else could misuse.
- **A GET must not change data.** It has no check, and `SameSite=Lax` sends the login cookie with a link from another site.
- **Do not add a WebSocket route here.** It starts with a GET, so it has no check, and a page of a sibling subdomain can open it with the login cookie.
- Weave sends no CORS headers, so a script of another site cannot read an answer. A layer of yours that adds them changes that.
- Behind a proxy that changes `Host`, call `Security::trust_origin` with the public origin, as for a form action.
- `Security::no_origin_check` turns the check off for these routes too.
- Weave has no rate limit. The proxy in front of the server has one.

The example is [`examples/approvals`](../../examples/approvals).
