# ADR 0011: server functions and progressive form enhancement

Status: accepted (2026-12-14)

## Context

[ADR 0006](0006-forms-and-origin-check.md) added HTML form actions that work without JavaScript.
Two gaps remained:
1. Submitting a form still triggered a full page reload, even when JavaScript was available.
2. An island that needed to call server-side Rust logic had to define a hand-written axum route, serialize JSON manually, and wire `fetch` and error handling by hand.

## Decisions

### Server functions (`#[server]`)

1. **One `async fn` generates both sides.** `#[server]` (in `weave-macros`) requires an `async`, non-generic function returning `Result<T, ServerFnError>` with plain identifier arguments.
   - Under `cfg(feature = "ssr")`, it keeps the function body and emits a hidden `__weave_server_fn_<name>()` helper returning `ServerFnRoute`.
   - Under `cfg(not(feature = "ssr"))`, it replaces the body with a client stub that serializes arguments as JSON and calls `weave::server_fn::call`.
2. **Default endpoint and optional custom path.** `#[server]` mounts at `POST /_weave/fn/<name>`. `#[server(path = "...")]` overrides the suffix or sets an explicit absolute path.
3. **Auto-registration via `weave-build`.** `weave_build::generate()` scans `src/server/` and route/island modules for `#[server]` functions and registers each generated `ServerFnRoute` on `App` via `App::server_fn` inside `app()`.
4. **Optional `PageRequest` access.** If the first parameter has type `PageRequest`, the macro omits it from the client signature and injects the server request at runtime. Server functions can therefore read `request.state()`, `request.extension()`, `request.cookie()`, headers, and query parameters.
5. **Same security and runtime envelope as actions.** Each `POST /_weave/fn/<name>` runs inside `App::middleware` and `Security` layers:
   - enforces `Security::check_origin` (403 JSON error on failure);
   - requires `content-type: application/json` (415 otherwise);
   - enforces `App::body_limit` (413) and `App::timeout` (408 on slow body, 500 on slow handler);
   - catches panics (500) and always sets `cache-control: no-store`.
6. **Browser `fetch` client.** On `wasm32`, `server_fn::call` reads `<meta name="weave-base-path">`, prepends it to the endpoint path, sends `POST` with `credentials: "same-origin"` and `content-type: application/json`, and decodes either `R` or `ServerFnError { status, message }`.

### Progressive form enhancement (`App::enhance_forms`)

7. **On by default, zero-JS fallback preserved.** `App::enhance_forms(true)` is the default. With JavaScript off, standard `<form method="post">` submits directly to the page `action` as before.
8. **Emitted only when needed and CSP-hashed.** The server scans rendered HTML for an enhanceable `<form method="post">` (skipping `GET` forms, other encodings than urlencoded and `multipart/form-data`, and forms with `data-weave-reload`). Only when one is present does the server emit the small inline enhancement script, and `Csp` hashes it automatically like every other inline script. A page with `<main data-weave-shell>` gets the script of [ADR 0031](0031-soft-navigation.md) in its place.
9. **In-place updates for 303 and 422.** When JavaScript is on, the script intercepts same-origin POST forms of the types `application/x-www-form-urlencoded` and `multipart/form-data` (amended 2026-12-19, [ADR 0016](0016-file-uploads.md); the `form…` attributes of the pressed button win), prevents concurrent double submits, and posts with `fetch`, with its defaults: same-origin credentials, and redirects are followed.
   - For an HTML response (including a followed 303 redirect or a 422 validation view), it parses the HTML with `DOMParser`, updates `document.title`, updates the address (decision 15), and swaps `<main>` (or `<body>` children, stripping scripts) in place without a full page reload.
   - Back and Forward to another page load that page (decision 16).
   - Islands follow the swap (amended 2026-12-18, [issue 38](https://github.com/chrischeng-c4/weave/issues/38)). The script fires `weave:before-swap` and `weave:after-swap`; the islands of the old region are unmounted and the ones of the new region are mounted. See [architecture](../architecture.md#islands-after-a-form-swap).
   - An answer can bring the first island to a page. The POST is already sent then, so a full navigation would post again or read a one-time flash twice. The script loads the browser package instead. For this, a page with an enhanced form in an app with islands has the hash of the loader and `'wasm-unsafe-eval'` in its `script-src`.
10. **Opt-out at form or app level.** Add `data-weave-reload` to one form to force a full navigation, or call `App::enhance_forms(false)` to disable the script app-wide. With `enhance_forms(false)` and no islands, a page sends no JavaScript.

### Sending, errors and focus (amended 2026-12-18, [issue 23](https://github.com/chrischeng-c4/weave/issues/23))

11. **Sending state.** While a post is on its way, the script sets `aria-busy="true"` on the form and `aria-disabled="true"` on the pressed submit button. It does not set `disabled`, which would take the focus away. A second submit in that time is ignored.
12. **What is swapped.** A 2xx or 422 HTML answer is swapped in. A followed redirect that ends with another status is opened as a page, because the post already succeeded. A 2xx answer that is not HTML is opened as a page, as before.
13. **Error state.** When the server cannot be reached, or the answer has another status, nothing is swapped, so the typed text stays. The script sets `data-weave-error` on the form (`network` or the status number) and fires `weave:error` on it. The event bubbles and has `detail.status` (0 for `network`). The attribute is removed when the next post starts. The script never posts again by itself. An app can show a message with CSS alone, so it needs no script and no change of its policy.

    A post that has no complete answer after 60 seconds is aborted with an `AbortController` and ends in the same state, with `network` (amended 2026-12-18, [issue 48](https://github.com/chrischeng-c4/weave/issues/48)). Without a limit, a connection that hangs blocks every enhanced form of the page. The limit is longer than two times `App::timeout` (30 s), because a followed redirect has a second server deadline. It has no setting.
14. **Focus.** After a swap the focus goes to the first element of the new region with `aria-invalid="true"` or `autofocus`. Without one, unless the path of the address changed (decision 15), it goes to the first field of the form at the same position as the submitted one. Otherwise it goes to the `<h1>` of the new region, or to the region, which get `tabindex="-1"`. The focus does not move when the user moved it outside the replaced region, or when the form is outside it.

### The address (amended 2026-12-19, [issue 80](https://github.com/chrischeng-c4/weave/issues/80))

15. **The address is the one that a browser without JavaScript shows.** For a swapped answer without a redirect, it is the address that the form posted to: the `action` of the form or the `formaction` of the pressed button, with its query and fragment, or the address of the page when that attribute is absent or empty. After a followed redirect, it is the address that the redirect led to, as before. The script adds a history entry with `history.pushState` only when the address changes, and it does this before `weave:before-swap`, so the islands and the new content see it. An answer that is not swapped does not change the address. This applies to 2xx and 422.

### Back and Forward (amended 2026-12-24, [issue 201](https://github.com/chrischeng-c4/weave/issues/201))

16. **Back and Forward load the page only when the path or the query changes.** A browser fires `popstate` for each move between two entries of one document, and also for a click on a link inside the page, such as `#notes`. Until this change the script loaded the page again for each of them.
    - The script keeps the address that the content belongs to, without its fragment. It reads it when it starts, after each swap and at each click. At `popstate` it compares that address with the new one. When they are equal, it does nothing, and the browser scrolls. When they differ, it loads the page with GET.
    - **The page gets a document of its own.** The script first gives the entry the target with a `?` or a `&` at the end of its query, with `replaceState`, and then calls `location.replace` with the target, in a task of its own (in the task of the `popstate`, Firefox 162 can add an entry and keep the one with the `?`, [issue 182](https://github.com/chrischeng-c4/weave/issues/182)). With the same address, that call would act as a reload, or load nothing when the address has a fragment. After a plain `location.reload()`, the entries of the old document stay together. When the page then comes without a form, it has no script, and Forward changed the address and nothing else. This was seen in Chrome 159, and a test holds it.
    - **A browser can keep the document that was left** and show it again at Forward, with no `popstate`. Firefox does: the content and the address were those of the moment it was left. So the document remembers that it left, and when it is shown again (`pageshow` with `persisted`), it calls `location.reload()`, which loads the address of the entry. Seen in Firefox 162 ([issue 182](https://github.com/chrischeng-c4/weave/issues/182)); tests hold it for this script and for the one of [ADR 0031](0031-soft-navigation.md).
    - **Firefox can also show a kept document at an entry of another page,** because it keeps one document for all entries that one document made with `pushState`. The script then compares the address of `navigation.currentEntry` with the one of the document, and reloads when they differ ([issue 242](https://github.com/chrischeng-c4/weave/issues/242); [ADR 0031](0031-soft-navigation.md), decision 15, has the details and the limit for a browser without the Navigation API).
    - **When the user moves again while the page of Back still loads,** Firefox does not drop that load, and the page would replace the answer. So the script calls `window.stop()` at the next `popstate`, in Firefox only, because it would end the event streams and the requests of the page in Chromium ([ADR 0031](0031-soft-navigation.md), decision 21).
    - The entry keeps the path and the query of the target, because the user can go Back or Forward again before the page is there. With the address of the content that is shown, the page would be gone from the history. When the user goes on or stops the load, the entry keeps the `?` or the `&`, also when its page loads later. Each unfinished Back or Forward to it adds one more character. `PageRequest::query` ignores a `&` without a name.
    - So a click on `#notes`, Back from it and Forward to it load nothing. This is also true after a post: the answer stays, also one that only a POST gives. Back to the page before the post loads that page.
    - The script reads the address at a click because an island can change the query with `replaceState` or `pushState`. A click on `#notes` after that loads nothing. When the island adds an entry while it handles a click, Back from it loads the page, as before this change.
    - **An island that adds an entry at another time handles `popstate` itself.** Examples are an entry after a `fetch`, at a key or from a timer. The script does not see it before the next click. Until then, Back from it changes the address and loads nothing, and the content of the entry stays until the island changes it. After a click, Back loads the page. Before this change, the reload hid that. On a page without an enhanced form there never was one, so such an island needs the handler there too.
    - An answer can have the path and the query of the page, but another fragment: a form with `action="/list"` on `/list#notes`. Back then changes only the fragment, and the answer stays.

### A form that goes to another app (amended 2026-12-27, [issue 234](https://github.com/chrischeng-c4/weave/issues/234))

17. **The page of another app is never put into this document.** Two Weave apps can be on one origin, each with its own [base path](0010-base-path.md) ([guide](../operations/small-browser-file.md#two-apps-on-one-host)). The script checked only the origin, so a form of app A that posted to app B put the `<main>` of B below the header of A. The islands of B then met the WebAssembly of A. Now B gets a document of its own, and **the script never sends a post again that an action can have seen.** Both form scripts, this one and the one of [ADR 0031](0031-soft-navigation.md), have these rules:
    - **An address outside of the base path of the page is left to the browser,** before anything is sent. The script reads the base path from `<meta name="weave-base-path">`, as the one for links does. This needs nothing from the other app, so it also works for an older Weave and for another framework.
    - **For an app at the root, each path is inside of its base path,** so the address does not say that `/admin/save` is another app. The same is so for `/shop` and `/shop/admin`. There the server of B decides. The script sends `content-language: x-weave` with the post, which says that it understands a refusal. When B has a base path and the `Referer` of such a post is a page outside of it, B **refuses the post before it runs anything:** no middleware of the app, no action, no route of `App::api` or `App::merge`. It answers 412 with the header `weave-refused`.
    - **After a refusal the script sends the form one time through the browser,** as a real form with the same fields and files, to the address that refused. So the action runs one time, in a request that the browser makes, and its answer is a page of B. The fields are those of the first press: the `submit` handlers of the app do not run again, and a change of a field while the first request was on its way does not count.
    - **A redirect can be loaded again.** When the post was answered by a redirect that ends outside of the base path, or on a page that names another base path, the script opens that address with `location.assign`. The action ran one time, and the page of the other app is asked for two times. A message that it shows one time can be lost, as in [ADR 0031](0031-soft-navigation.md), decision 22.
    - **The refusal comes after the check of the origin.** A post that the check of the origin does not let through is not refused here. It goes on to the route, which gives its 403, or to a route of `App::merge`, which has no such check. The refusal is the same text for each request. It says nothing about B, its base path or its routes.
    - **The body of a refused post is read and thrown away,** by the bounds of [ADR 0038](0038-refused-request-bodies.md), so that Firefox gets the answer. The body goes over the network two times. For a large upload to another app, `data-weave-reload` saves the first one.
    - **Why these two headers.** A header of our own would make the request one that needs a CORS preflight. When an action redirects to another origin that allows it, the request would then fail where it works today. `content-language` with this value needs none, `x-weave` is a valid language tag for private use, and a browser removes it when it follows a 303. The `Referer` is the page of the form. The script asks for it with `referrerPolicy: "same-origin"`, because a page can have a policy that sends less. So the server of the own origin sees the address of the page also when the policy of the page is `no-referrer`; another origin does not get it.
    - **When B is not a Weave from v0.26.0 on, and its address is inside of the base path of A,** nobody refuses. A redirect is still loaded as a page when the page of B names its base path or, on a marked page, has another shell key. An answer without a redirect is put into the document of A, as before: the action has run, and only a second post could give the page to the browser. Put `data-weave-reload` on such a form. The same holds when something between the browser and B removes the `Referer`: B then takes the post.
    - **An app is known by its base path.** Two programs behind one proxy that both have no base path, or the same one, count as one app.

## Alternatives

- **Send the form with `fetch`, and again through the browser when the answer is from another app.** The action would run two times.
- **Ask the server first, with a request that has no body.** Each post of each app at the root would wait for one more request. The refusal costs only a form that goes to another app.
- **Press the form again (`requestSubmit`) after a refusal.** The `submit` handlers of the app would run two times, and one that stops a second press would stop the post.

- **Require islands for all mutations.** That forces WebAssembly onto simple CRUD pages that need no client state. Progressive form enhancement keeps zero-WASM pages fast and resilient.
- **Form-data encoding for `#[server]`.** JSON matches structured Rust types via `serde` cleanly and maps directly to `application/json` checks.
- **Full-document DOM morphing library.** Swapping `<main>` keeps the inline script tiny, dependency-free, and easy to audit under CSP.

## Consequences

- An answer with `<Suspense>` can arrive in parts. The script reads the complete answer and puts the parts in their places before the swap ([ADR 0018](0018-streaming-suspense.md)).
- Back and Forward to another path or query load the address again with GET, as a link does. The entry then has no `history.state`: an island that needs a value after that keeps it in the address. After such a load, Back inside that page can load it one more time, because the older entry belongs to the document before. A route that answers only POST, for example one of `App::merge`, then shows its GET answer (405), while a browser without JavaScript asks to send the form again. Redirect with 303 after such a post.
- `#[server]` functions cannot be generic and cannot return streaming responses or set custom `Set-Cookie` headers directly (use a form `action` or an `App::merge` route when cookie mutation is required).
- Swapping `<main>` replaces DOM nodes inside `<main>` on form submission. An island inside `<main>` starts again after a swap. Place an island outside `<main>` when its state must stay.
- A `<main>` inside an island is not supported: the script would replace DOM that the island owns.
- `fetch` cannot follow a redirect to another origin (`PageResult::ExternalRedirect`): the form shows the error state although the action ran. Give such a form `data-weave-reload`.
- A `network` error does not say whether the server ran the action. A second send can do it twice. This is also true after the 60 second limit.
- An action that can take longer than 60 seconds needs `data-weave-reload` on its form.
- The body of an answer that is not 2xx and not 422 is not shown, for example the 403 of the origin check or a 500 page. The app styles `form[data-weave-error]`; without that style, the user sees no message.
- The script is limited to 4 KB before compression, and a test holds that limit. The first plan asked for 2 KB. The script passed that without a test, and the error state and focus do not fit in it. The limit was 3.5 KB until the script also had to bring the styles of an answer (2026-12-20, [ADR 0023](0023-component-styles.md), decision 12). Decision 16 fits into it: the script had 4,022 bytes before and 4,052 then. With the corrections for Firefox of 2026-12-25 it had 4,096. Shorter calls of the DOM then made room for those of 2026-12-26, and it has 4,093.
- [Todo tests](../../examples/todos/tests/) verify the JS-off path and the enhanced path under CSP. [Island tests](../../examples/hello/tests/v04_browser.rs) check repeated submissions, redirects and a response that introduces the first island.
