# ADR 0031: soft navigation for links

Status: accepted (2026-12-24, [issue 170](https://github.com/chrischeng-c4/weave/issues/170), epic [168](https://github.com/chrischeng-c4/weave/issues/168)). [Step 1](#1-a-link-inside-the-page-does-not-load-it-again), [step 2](#2-the-frame), [step 3](#3-the-links) and [step 4](#4-late-parts) are built. [Step 5](#5-an-example-and-the-guide) has its example and its guide; the [manual checks](../operations/soft-navigation-checks.md) are not done yet. The maintainer accepted the recommendation in each of the [four choices](#choices-of-the-maintainer).

## Context

A click on a link loads a whole page. In a console with many screens, each click ends the event stream of the shell, closes an open drawer and starts the WebAssembly again.

An enhanced form does not have this problem. Its script replaces only `<main>`, and the islands outside of it go on ([ADR 0011](0011-server-functions-and-progressive-forms.md)). This ADR gives links the same way, for an app that asks for it.

In this text, the **region** is the `<main>` that is replaced, and the **shell** is all that is around it.

### What exists today

The column "Today" is the state of 2026-12-24, before [step 1](#1-a-link-inside-the-page-does-not-load-it-again).

| Part | Today | With links |
|---|---|---|
| The two events `weave:before-swap` and `weave:after-swap`, and the islands that follow them | `mount_islands` unmounts the islands in the old region and mounts those of the new one. The others stay. | Used as it is. No change in the browser package. |
| Component styles of the answer | The form script adds them to `document.adoptedStyleSheets` ([ADR 0023](0023-component-styles.md), decision 12) | Used as it is |
| The late parts of an answer | The form script waits for the complete answer and puts the parts in their places | Changes: decision 14 |
| The address | `history.pushState` before the swap | Used, with a mark in the state of the entry |
| Back and Forward | `popstate` loads the page again. An island in the shell then starts again. | Changes: decisions 15 and 16 |
| The `<head>` | Only `<title>` follows | Changes: decision 11 |
| Which answer can be swapped | Each HTML answer with 2xx or 422 | Changes: decisions 5 to 8 |
| The focus | [ADR 0011](0011-server-functions-and-progressive-forms.md), decision 14 | The same goal, another rule for when: decision 18 |
| The scroll position | The script does nothing | New: decision 17 |
| The size of the script | 4,022 of its limit of 4,096 bytes | A second, larger text: decision 4 |

`popstate` also had a bug. A click on a link to a place in the same page, such as `#notes`, fires `popstate` too. So a page with an enhanced form loaded again on such a click. This was seen in Chrome 159. [Step 1](#1-a-link-inside-the-page-does-not-load-it-again) corrected it: [ADR 0011](0011-server-functions-and-progressive-forms.md), decision 16.

## What an app writes

```rust
pub fn layout(page: View) -> View {
    view! {
        <html lang="en">
            <head>…</head>
            <body>
                <nav><a href="/approvals">"Approvals"</a> <a href="/reports">"Reports"</a></nav>
                <Notifications/>                       // an island with an event_source: it goes on
                <main data-weave-shell="console">{page}</main>
            </body>
        </html>
    }
}
```

A layout gets the page and not the request (`fn(View) -> View`). So it cannot add the [base path](0010-base-path.md) to a link, and it cannot write `aria-current`. An app that needs either writes the shell in a function that takes the request, and each page calls it, as [`examples/console`](../../examples/console) does. [Issue 239](https://github.com/chrischeng-c4/weave/issues/239) is about the design of a layout that knows the request.

That is all. The links stay plain links. Between two pages with the shell `console`, a click replaces `<main>`. A page without the attribute, or with another name, loads as a whole page.

**Give a login page a name of its own,** for example `data-weave-shell="login"`. After the login, the console then loads as a whole page. Without a name, the login form is an enhanced form of today, and it puts the console's `<main>` into the login page. `data-weave-reload` on that form is the other way.

```html
<a href="/reports/2026.csv" download>Report</a>          <!-- the browser does it, as today -->
<a href="/legacy" data-weave-reload>Old console</a>      <!-- a whole page, as for a form -->
```

```css
main[aria-busy="true"] { opacity: .6; transition: opacity .2s .15s }
```

## Decisions

### Turning it on

1. **`<main data-weave-shell="name">` turns it on, and says which shell the page has.** Only links of such a page are enhanced, and only an answer with the same shell is swapped. The name is any text of the app. A page without the attribute is as today.
   - A layout gets only its page, and not the request (`fn(View) -> View`). So the place that writes the shell is also the place that knows its name.
   - The attribute counts on the first `<main>` that is outside of an island and of a `<Suspense>`. It does nothing on a later one, inside an island and inside a `<Suspense>`, and the server reports that on the standard error stream. A `<main>` in one of these does not count as the first, so the script finds the region by its shell key (decision 5) and not as the first `<main>`. `<Suspense>` means its content, also when it is ready at once or comes as a late part, and its fallback. Otherwise the speed of the server would decide whether the page has a shell.

| Option | Why not, or why |
|---|---|
| `App::enhance_links(true)` alone | One switch for the app, like `enhance_forms`. But the script cannot know that the login page has another shell. It would put the login form into the console, with the menu of the user who is signed out. |
| The switch, and an attribute for the pages with another shell | Safe only when nobody forgets the attribute. |
| A mark on each link, or on a `<nav>` | An app can start small. But a link in the content needs the mark too, and it does not say anything about the shell of the target. |
| **The name of the shell on `<main>`** | One attribute in one place. When it is missing, the page is as today. |

2. **`data-weave-reload` on a link, or on an element around it, leaves the click to the browser.** On a form it still counts only on the form itself.
3. **The script takes a click when all of this is true.** Otherwise the browser does what it does today.
   - A `<base target>` counts as the `target` of a link that has none.
   - It is the main button without Ctrl, Meta, Shift or Alt, and no handler called `preventDefault`. A handler of an island runs first.
   - The element is an `<a href>`, with no `download` and with no `target`, or `_self`. It is not in `contenteditable` text, where a click places the caret.
   - The address has the same origin and is inside the base path ([ADR 0010](0010-base-path.md)), which the script reads from `<meta name="weave-base-path">`.
   - It is not a link to a place in the same page. The browser scrolls there itself.
   - A link to the address that is shown now counts. It loads the region again and adds no entry.
   - `element.click()` on a link counts too, so an island can navigate with a link.
4. **The script is inline, and its text is the same on each marked page,** so `Csp` has one more hash and no new source. It holds the code for links and, with `App::enhance_forms`, the code for forms: a page that a click brings can have the first form. For the same reason, such a page in an app with islands has the policy of a page with a form: the hash of the loader and `'wasm-unsafe-eval'`. An attribute of the `<script>` element carries the loader, which is only on some pages. The frame of decision 5 is on `<main>`.

| Option | Why not, or why |
|---|---|
| A file below `/_weave/` | The browser keeps it, and `script-src 'self'` allows it. But a page then waits for one more request before a click works, and the static export has one more file. An app does not see the difference, so this can change later. |
| **Inline** | The way of the form script. Each marked page and each answer is about 3 KB larger with gzip. |

### Which answer is swapped

5. **The server says which pages fit together.** It writes a **frame** on the marked `<main>`, as `data-weave-frame`: a hash of the things below, which a swap does not change and which can make the page of the answer wrong. The script swaps an answer only when its frame is equal to the one of the page. The frame covers:
   - the name of the shell;
   - the [base path](0010-base-path.md) of the app (since 2026-12-27, [issue 234](https://github.com/chrischeng-c4/weave/issues/234)). Without it, two apps on one origin without a package name had the same frame, and a click in the one at the root put the region of the other into its shell. It is in the shell key too;
   - the attributes of `<html>` and `<body>`, for example the language, each `<base>` and each `<meta http-equiv>`, also one in the region;
   - each stylesheet, each `<style>` and each script that runs, when the app wrote it outside the region;
   - the value of the session, when the app has `App::sessions` and the request carries a valid one. It goes in as an HMAC with the signing key of `Sessions::new`, so that the hashes in the page cannot test a guess of the value. The expiry does not count, and neither does the key that signed the cookie, so a session that is renewed with the same value keeps the frame. "The same value" means the same bytes of its JSON: a value with a `HashMap` or a `HashSet` can be written in another order each time;
   - the text of the Weave script, the address of the browser package with its hash ([ADR 0017](0017-hashed-browser-package.md)), and the value of `App::version`, when there is one. In `weave dev`, which has no hash and no version, the build counts.

   The order of the attributes of an element does not count. The order of the stylesheets, styles and scripts does. The text of the Weave script is the one of the marked page: links with forms, or links alone with `enhance_forms(false)`.

   **All else in the shell can differ under one frame,** for example the text of the menu or the props of an island. The shell then stays as it is (decision 12).

   **The frame describes the page as the server sends its first part.** What a late part brings is not known then: see [Consequences](#consequences).

   So a page that brings its own stylesheet or script with `Head` loads as a whole page. The hash has only content in it, so two servers with the same build and the same signing key agree. After the key is changed, the first click loads the whole page.

   **What Weave itself adds to a page is not in the frame,** because it depends on the page: the loader of the islands, the scripts and the `<noscript>` style of a page that streams, the rules for `weave-island` and `weave-suspense`, and the component styles. The address of the package counts on each page, also on one without an island. Under strict style attributes, a marked page of an app with islands has the rule for `weave-island` from the start. The script sets the `display` of a `<weave-suspense>`, as the form script does.

   **The session counts because another tab can change the user.** Without it, a click would put the content of the new user into the shell of the old one. An app with a login of its own must do the same. A layout does not get the request, but a page does, and its `Head` can set an attribute of the document: `<Head><html data-user=key/></Head>`. The value is a text that differs for each user and role, and that everybody who sees the page may read.

   **A part of the frame is also a text of its own, the shell key:** a hash of the name, the base path, the HMAC of the session and the attributes of `<html>` and `<body>`, and for a response that changes the session also of the new value (decision 6). The server writes it on the marked `<main>`, as `data-weave-shell-key`, also when the page has no frame. Forms use it (decision 22). The script reads the key of the page one time, when it starts, because a swap replaces `<main>` and not the shell.

   **The frame is on `<main>`.** The first draft of this ADR had it on the script. The script comes at the end of the page, but with step 4 the script needs the frame together with the region. On `<main>` the frame is also there on a page without a form, before step 3 brings the script.

6. **A page with the attribute has no frame when a swap would show it wrong.** The browser then loads it, both when a click leads to it and when a click leaves it. The page still has the script, which then leaves each link to the browser. Its forms follow decision 22, so a login page with a `<style>` in its region works too. The server reports it one time for each route and reason. The 404 page and the error page have a name of their own there.
   - Its region has a `<style>` with a text or a script that runs. A script in a parsed document never runs. A `<style>` can be blocked: the policy of the first page stays for the life of the document, and it does not have the hash. The rule is the same for an app without `Csp`, so that turning the policy on does not change a page. Data such as `application/ld+json` is not concerned. A script with a `src`, an `href` or an `xlink:href` counts also when it has no text: a script in an SVG loads its code from `href`.
   - It sets its own `content-security-policy`, or the one with `-report-only`. The browser would go on with the policy of the page before. A page that answers `PageResult::NotFound` gives its headers to the 404 page, so that page has no frame then.
   - Its response changes the session: it starts a session with another value, for example at a sign-in, or ends the one of the request. The page was made for the session of the request, and the browser has another one after it. Weave reads the last `set-cookie` of the session and compares its value with the one of the request. So a session that is renewed with the same value (the same bytes, decision 5) keeps the frame, also on every page. A value that changes on each request, for example the time of the last visit, takes it away, and decision 5 would give another frame then in any case. The shell key of such a page has the HMAC of the new value too, or that there is none, so it is not the key of any page that leaves the session as it is. A form on it that leads through a redirect then loads a whole page (decision 22). When a page answers `PageResult::NotFound`, the 404 page can set a cookie of the session too. A change by either of the two counts, also when the cookie of the page, which the browser gets last, leaves the session as it is: that costs one whole page load. With the key of the request, a page that signs a user in would have the key of the signed-out pages, and the next sign-out could put one of them into this shell.

7. **Everything else loads as a whole page:** an answer without a frame or with another one, an answer that is not HTML, an answer to a click or Back that has a `content-disposition` other than `inline` or the CSP directive `sandbox`, no answer, and no complete region within 60 seconds. The limit is the one of an enhanced form, and it is longer than two times `App::timeout`. A shorter one would make the server do the work of a slow page twice. The limit ends with the swap: late parts (decision 14) have only the limit of the server.
   - After an answer, the browser loads the address where the answer came from, so a redirect that works only once is not asked again. Without an answer it loads the address of the link, and shows its own error page.
   - The server then sees two GET requests. A message that is shown only once can be lost.
8. **The status does not matter.** A 404 page inside the same shell is swapped in, and the stream of the shell goes on. That is safe, because the frame says so. An error page of a proxy, and the built-in pages of Weave, have no frame.

| Case | What happens |
|---|---|
| A redirect inside the console | The answer is swapped, and the address is the one of the redirect. |
| The session ended, and the server redirects to the login page | Another frame, or none: the login page loads as a whole page. The old shell and its islands are gone. |
| A redirect to another origin | `fetch` cannot follow it: the browser loads the link. |
| A new version is on the server | Another package or version, so another frame: the click loads the whole page, with the new islands. |
| A CSV or a PDF without `download` | The script stops its request, and the browser asks again and saves the file. |

| Option for "do these pages fit" | Why not, or why |
|---|---|
| The script compares the two documents | It must compare each part of the head, and a script of a third party that adds elements makes every page different. |
| A header of the request, and the server answers with less or with "load it" | The same URL has two answers, so caches need `vary`, and a static export cannot do it. |
| **A hash from the server** | One comparison in the browser, and the rules have native tests. The answer is the page that everybody gets. |

9. **A new version is the reason for a whole page, and not for a swap.** The props of a new island do not have to fit the old WebAssembly. Such an island would stay without a function. This keeps decision 2 of [ADR 0026](0026-new-version-signal.md): Weave loads no page by itself, because the user asked for another page. The state of the shell is lost then. Decision 19 protects what is not saved. Without `App::version`, a change of the server alone is not found. A change of the package, of a stylesheet or of Weave is. While two versions run, a click can load the whole page more than once. `new_version` does not change.

### The swap

10. **The order.** The address changes, then `<title>` and the head, then the component styles, then `weave:before-swap`, the new `<main>`, `weave:after-swap`, the focus and the scroll position. So the islands see the new address when they start, as after a form.
    - **Only an answer of this origin is read.** `fetch` follows a redirect to another origin when that origin allows it with `access-control-allow-origin`. The script compares the origin of the address where the answer came from, and loads the address that it asked for when it differs. The browser then follows the redirect itself.
    - **Nothing runs that a whole page would not run.** Before the region goes into the page, the script takes out each script that runs, and each `<noscript>` is read as an inert `<template>` (decision 11). A page with a frame has no such script, but an answer to a form can have one, and so can a late part. The parser of the answer reads a `<noscript>` as elements, so its images and styles would load although JavaScript is on. A script with data, such as `application/ld+json`, stays. An attribute such as `onclick` or `onerror` is not taken out: the policy of the page blocks it, and without a policy a whole page runs it too. The policy of the first page stays for the whole document.
11. **The head.** `<title>`, each `<meta>` with a `name` or a `property`, and `<link rel="canonical">` become those of the answer. An element that is equal stays, and so do the ones of Weave, whose names start with `weave-`. So the address that a phone shares and the `theme-color` are right. All other elements of the head stay, and a stylesheet or a script cannot differ (decision 5). An answer to a form that has no `<title>` is a fragment: the head and `aria-current` stay, as with the form script of today. The script reads each `<noscript>` of an answer outside of its scripts as a `<template>`: its content then does nothing, and an image in it does not end the head for the parser. The styles of components are added and never removed: their class names do not collide. The names of `@keyframes` and custom properties can: see [Consequences](#consequences).
12. **The shell stays as it is, with one exception: `aria-current` of its links.** For each link of the shell with the same `href` in the answer, the script takes the `aria-current` that the server wrote there. A link inside an island is left alone. Otherwise the menu would name the wrong page to a screen reader. All else that differs from page to page belongs into the region or into an island.
13. **While the answer is on its way,** the region has `aria-busy="true"`, and the app styles it. The browser shows no progress of its own for a `fetch`. Weave shows nothing.
14. **A page with `<Suspense>` shows its fallbacks at once.** The script swaps when it has the region and the frame, and does not wait for the end of the answer. Each late part then goes to its place with the two events, as on a page that streams ([ADR 0018](0018-streaming-suspense.md)). A part for a place in the shell is dropped.
    - The script reads the body of the answer piece by piece. While the answer has a boundary that waits (`data-weave-id`), it parses all that it has so far with `DOMParser` after each piece. **A node is complete when another node follows it:** the region, a part, which its script follows, and a component style. The parser closes an element that is cut off, so the element alone says nothing.
    - **The first draft wrote the pieces into a document of `createHTMLDocument` with `document.write`.** The script reads each `<noscript>` of an answer as a `<template>` (decision 11), and a piece can end in the middle of that tag, or in a script that has its text. To handle that does not fit the size limit. Parsing again costs time for a large page with many pieces, and only a page that streams pays it.
    - A script that would run is taken out of a late part, as out of the region (decision 11).
    - The `aria-current` of the shell (decision 12) is set at the swap, and again when the answer is complete: a link after `<main>` can come in a later piece than the region.
    - A late part can bring the first island. The script then loads the package, as after the swap.
    - A browser that cannot read the body of an answer piece by piece (`Response.body`) waits for the complete answer, and swaps one time.
    - When the connection breaks after the swap, the fallbacks stay, as on a whole page.

| Option | Why not, or why |
|---|---|
| Wait for the complete answer, as the form script does | Less code. But the page with slow data, for which an app wrote `<Suspense>`, would then be slower with this feature than without it. |
| **Swap first, then the parts** | The click feels as today or better. It is a [step](#4-late-parts) of its own, and until then the script waits. |

### Back, Forward and the scroll position

15. **Back and Forward load the region again, with GET,** by the same rules as a click. An entry that a form made is the same. A Back that loads a whole page leaves the document; a browser that keeps it and shows it again, as Firefox does, gets a reload ([ADR 0011](0011-server-functions-and-progressive-forms.md), decision 16).
    - **A kept document can belong to another entry.** Firefox keeps one document for all entries that one document made with `pushState`. When Back loads a whole page in the middle of them, and Forward loads a new document for the last one, a later Back to the first entry shows the document that was kept for the last one, with its address. It needs no speed: it happens each time with small pages without Weave, when no event stream is open (Firefox 162, [issue 242](https://github.com/chrischeng-c4/weave/issues/242)). Chromium loads the right page. So at `pageshow` with `persisted`, the script compares the address of `navigation.currentEntry`, which is the one of the right entry, with the address of the document, and reloads when they differ. That load is the one of the right entry. A browser without the Navigation API (Firefox before 147) still shows the wrong page there: without it, the script cannot see the difference, and a reload of each kept page would lose what the user typed. Two entries can differ only in the fragment. A step from another page to such an entry can show the document with the address of the other one, and the script loads it again, also when the content was the same: it can have been another region (decision 15), and the address would be wrong.
    - **When an answer does not fit, the page loads as a whole, with a document of its own.** The script first gives the entry the target with a `?` or a `&` at the end of its query, with `replaceState`, and then, in a task of its own, calls `location.replace` with the target, as the form script does ([ADR 0011](0011-server-functions-and-progressive-forms.md), decision 16). With the address of the target alone, that call would act as a reload, or load nothing when the address has a fragment. The mark stays on the entry. A plain `location.reload()` is not enough. The entries of one document stay together, and when the new page has no script, for example the built-in 404 page, Forward would change the address and nothing else. Both were seen in Chrome 159.
    - The first draft gave the entry the address of the region that is shown. Step 1 found that the target is then gone from the history when the user goes Back or Forward again before the page is there. So the entry keeps the path and the query of the target, and a test holds that sequence. When the user stops the load, the entry keeps the `?` or the `&`.
    - A page that is loaded so starts at its top: `location.replace` makes an entry without a mark, so the saved position is not found.
    - Nothing is kept in memory. A copy of the old region would show old data, and its islands are gone.
    - **Each entry has a mark in its `history.state`:** an ID for its scroll position, and the ID of the region that it belongs to. The script marks the entry of the page when it starts, and each entry that it makes.
    - **When the target belongs to the region that is shown, nothing is loaded.** That is an entry for a fragment, or one of an island. For any other mark the region is loaded.
    - **An entry without a mark** comes from a click on a fragment, or from an island. When its address differs from the one that is shown only in the fragment, the script marks it with the region that is shown and loads nothing. Otherwise it loads the region.
    - An island can add entries of its own, for example for a tab. It keeps the mark: `pushState({...history.state, tab: 2}, …)`. Then Back inside the page is left to the island, and these entries share one scroll position. Without the mark, Back to another path or query loads the region for that address, and the island starts again. An island that adds an entry with the same path and query must keep the mark.
    - An answer to a form is a new region with a new ID.

16. **The History API, and not the Navigation API.** `popstate` and `pushState` are what the forms use, and all browsers of Weave have them.

| | History API | Navigation API |
|---|---|---|
| Browsers ([MDN data](https://github.com/mdn/browser-compat-data)) | All that run the package of Weave | `intercept` in Chrome 105, Firefox 147 and Safari 26.2. An older one loads whole pages. |
| Which clicks count, stop at a new click, scroll position | The script does it | The browser does it |
| When the address changes | When the answer is there | At the click. A click that is replaced by another one leaves an entry that was never shown (seen in Chrome 159). `precommitHandler` solves it from Chrome 141, Firefox 147 and Safari 27.3. |
| A redirect | `pushState` with the last address | `replaceState` stops the navigation that runs (seen in Chrome 159), so this also needs `precommitHandler` |

It is the better base when Safari 27.3 is old enough. The change would not be visible to an app.

17. **The scroll position.** After a click the region starts at its top, or at the element of the fragment. After Back or Forward it is where the user left it.
    - The script keeps the position of the region and of each element around it, because a console often scrolls in an inner element. It keeps them for each entry in `sessionStorage`, so they are there after a reload. Without the storage, the page starts at its top.
    - `history.scrollRestoration` belongs to one entry, and a new entry copies it. The script sets it to `manual` before it leaves an entry: the browser would scroll before the content is there. From then on the script also handles Back between two fragments of one region. When the page goes away it sets `auto`, so the browser restores a reload itself. When the page comes back from the back/forward cache, it sets `manual` again.
    - An entry that was made before the first soft navigation is still `auto`. The browser can then scroll the old region for a moment, before the new one is there.
    - After Back to a page with `<Suspense>`, the region can be too short at first. The script sets the position again after each late part, until the user scrolls with a wheel, presses a key, or presses a button or a finger on the page.
    - A fragment whose element comes in a late part scrolls to it when it is there, one time, unless the user did one of these before.

### Focus and screen readers

18. **After each soft navigation the focus goes to** the target of the fragment, when the link has one, else to the first element of the region with `aria-invalid="true"` or `autofocus`, else to its `<h1>`, else to the region. An element that cannot have the focus gets `tabindex="-1"`. A screen reader then reads the heading, which says where the user is. Give each page an `<h1>`.
    - The focus moves when it was on the link, in the old region or nowhere. So it also leaves a link of the menu, which a form in the shell does not do. When the user is typing in the shell by then, it stays.
    - It does not scroll. Decision 17 does.
    - There is no live region that says the title. It would speak at the same time as the heading.

| Option | Why not, or why |
|---|---|
| Leave the focus on the link | A screen reader then says nothing, and Tab goes on in the menu. |
| A live region with the title, as some frameworks do | It works without an `<h1>`. But Weave adds a hidden element to each page, and the keyboard is still in the menu. |
| **The heading gets the focus** | The rule of an enhanced form after a change of the path. |

### What goes on, and what stops

19. **Work that is not saved is safe.** A soft navigation fires no `beforeunload`, so a page that warns the user would lose its warning. Before each one, the script sends a `beforeunload` event to the window itself. When a handler objects, it leaves the navigation to the browser, which asks the user as today. So an app writes nothing new.
    - The event is a real `BeforeUnloadEvent`, from `document.createEvent`. A handler can object in three ways: `preventDefault`, a `returnValue`, or a text that `onbeforeunload` returns. A plain `Event` would miss the last two. All three were seen in Chrome 159.
    - At Back and Forward the address has changed already. The script first adds an entry with the address of the region that is shown, and then, in a task of its own, calls `location.replace` with the target (in the task of the `pushState`, Firefox 162 adds an entry instead, [issue 182](https://github.com/chrischeng-c4/weave/issues/182)), so the browser asks. When the target has a fragment and differs from that address only in it, `location.reload()` follows, because `replace` alone loads nothing. This also holds for a page whose frame is gone: the question comes before anything changes the address. When the user stays, the address and the content belong together. When the user leaves, the target is in the history two times. In both cases the entries after it are gone. When the user stays, their next click on the page ends the mark that the document left (decision 15), so it is not reloaded later. Two cases are accepted, because the script has no room for more: a click on the page while the new document still loads ends the mark too, and a browser that keeps the old document then shows it as it was; and a user who stays and does not click again gets one reload when the browser shows the kept page later.
    - A `beforeunload` handler that does other work, for example closes a connection, would run too. [MDN](https://developer.mozilla.org/en-US/docs/Web/API/Window/beforeunload_event) says to use it only for this question.

| Option | Why not, or why |
|---|---|
| Nothing, and the app handles clicks itself | An app that turns the feature on loses data without a word. |
| A new event of Weave that can be stopped | The app writes the question itself and must keep both events in step. |
| **The event that apps have today** | The browser asks, in its own words. |

20. **The islands follow the swap.** This is what the code does today for a form.

| Part of an island in the old region | What happens |
|---|---|
| `load` | Cancelled when its scope ends. Its request is aborted when the function of the app uses the `Cancel`, as `http::Request` does. |
| `timeout`, `interval`, `debounce`, `event_source` | Ended with the scope |
| `write`, `write_each`, also with an upload | It goes on to its answer, and nobody is told ([ADR 0028](0028-loading-and-timers.md), decision 26). On a whole page load, the browser stops the request. |
| A request of the app's own | It goes on, unless `on_cleanup` ends it |
| `shared_signal` | It keeps its value. Today a click starts it again. |
| An island that the app mounted with `mount_islands_with_handles` | Not unmounted, and the islands of the new region are not mounted. The app does both, at `weave:before-swap` and `weave:after-swap`. |

All of an island in the shell goes on: its state, stream, timers, loads and writes.

21. **The last action of the user wins.**

| While this runs | the user does this | What happens |
|---|---|---|
| A click waits for its answer | clicks another link, or goes Back or Forward | The request is aborted. The click has no entry. |
| A click waits | sends an enhanced form | The request is aborted, and the post goes on. |
| A click waits | clicks a link or sends a form that the browser handles in this tab | The browser loads the page, and the request ends with the old one. |
| A click waits | clicks a link to a place in the page, opens another tab, or starts a download | The request goes on. |
| Back or Forward waits | goes Back or Forward again | The request is aborted. A page load that Back or Forward started is dropped too, see below. |
| Back or Forward waits | clicks any link, or sends any form | Back ends first, as described below. Then the click or the form does what it always does. |
| An enhanced form is on its way | clicks a link, or goes Back, so that another region or page is loaded | The post is not aborted, so the server gets it. Its answer is not shown and does not change the address. The new page can send its forms. |
| An enhanced form is on its way | clicks a link to a place in the page, goes Back inside the region, opens another tab, or starts a download | The post goes on, and its answer is shown. Its address follows [ADR 0011](0011-server-functions-and-progressive-forms.md), decision 15: an entry is added when it differs from the address of that moment. |
| A late part is on its way | clicks a link to another region, or goes Back or Forward to one | The rest of that answer is aborted, and the server drops its futures. |
| A late part is on its way | sends an enhanced form, clicks a link to a place in the page, or starts a download | The late parts go on. When the answer to the form is swapped in, the parts that still come find no place. |
| The first page still streams | clicks a link | Its late parts find no place and are removed ([ADR 0018](0018-streaming-suspense.md), decision 7). The server goes on with them. |

**Which leaves drop the answer to a post.** Only the ones that the script sees itself, in this tab:

- a click on an `http` or `https` link that it leaves to the browser: `data-weave-reload`, another origin, outside of the base path, or a page without a frame,
- a form that the browser sends to an `http` or `https` address, also one outside of the base path.

Before it drops the answer, the script asks the app's `beforeunload` handlers, as in decision 19. When one objects, the answer is kept, because the user can stay.

**When in doubt, the answer is shown, and not dropped without a word:** the server did the post already. The script does not see a navigation that a script of the app starts, such as `location.href`, or a click whose propagation a handler stops. It does not see the browser's own navigations: the address bar, a reload, and Back or Forward to an entry of another document. It does not count a link or a form with a `target` other than `_self`, also `_top`. A link or a form without a `target` of its own has the one of `<base target>`. It does not count a link or a form for another program, such as `mailto:`. The answer then shows as with the form script of [ADR 0011](0011-server-functions-and-progressive-forms.md), and it can take the place of a page that is still loading.

**A request that is aborted does not count.** When a click or Back is aborted and no other region is loaded, for example by Back to an entry of the region that is shown, the post is as before the click. An answer that arrived while the request still waited is dropped.

**A page load that waits, and Back or Forward again.** Chromium drops the load by itself. Firefox does not: the page arrives later and takes the place of the one that the user went to (Firefox 162, [issue 242](https://github.com/chrischeng-c4/weave/issues/242)). So in Firefox the script calls `window.stop()` at the next `popstate`, one time, and only after Back or Forward started such a load and the user has not clicked since.

- `stop()` also ends the event streams and the running requests of the page. In Chromium they go on after Forward, so the script must not call it there. No feature that a script can ask for says whether a browser drops the load, so the script asks for `InternalError`, a global that only Firefox has.
- In Firefox `stop()` takes nothing more away: the page load that waits has ended the streams and the requests already when it started ([ADR 0029](0029-browser-qualification.md), decision 7), and the stream gets no `error` event. So after Forward the page and what the user typed are there, but an island of the shell has to open its stream again with `reopen()`. This is a known limit. A test holds the result of each browser.
- A click on the page ends this, as it ends the mark of decision 19, because the script does not see that a load ended without a new page, for example with status 204. So `stop()` does not end what the page started after such a load. In the form script the click keeps the other part of the mark: a document that Back left and that is shown again is still loaded. Two cases are accepted: when the user clicks while the load still waits, the page of Back can still arrive; and when the load ended without a new page and the user goes Back or Forward without a click before, `stop()` ends what the page started since.
- Back and Forward that swap the region start no page load, so they end nothing.
- Safari was not tried.

**How a Back that waits ends.** The address is already the one of the target, and the old region is still there. So before a click or a form does anything, the script aborts the request and adds an entry with the address of the region that is shown. The address and the content belong together again, also when the post then fails or the user stays on the page. A relative link, `#notes` and a form without an `action` then mean the page that the user sees.

22. **A form on a marked page.**
    - Back, a newer navigation, the head, `aria-current` and the marks follow the rules above. The focus and the sending state follow [ADR 0011](0011-server-functions-and-progressive-forms.md), and the scroll position is not touched.
    - **When a post leads through a redirect to a page with another shell key, or with none, that page loads as a whole.** Examples are the page after a login, the login page after the session ended, and a page for another user or role. Today the script puts it into the old shell.
    - Only the shell key counts here, and not the whole frame. A page after a new deployment is swapped as today, and the next click loads the whole page. The reason is the one of [ADR 0011](0011-server-functions-and-progressive-forms.md), decision 9, and [ADR 0017](0017-hashed-browser-package.md): the answer was read already, and to load it again loses a message that is shown one time. For another shell key this ADR accepts that loss, because the page would be wrong. `data-weave-reload` on the form avoids it.
    - An answer without a redirect is swapped as today, because the post cannot be sent again.
    - **A form that goes to another app on the same origin follows [ADR 0011](0011-server-functions-and-progressive-forms.md), decision 17** (since 2026-12-27, [issue 234](https://github.com/chrischeng-c4/weave/issues/234)). An address outside of the base path is left to the browser, like a link. A post that the other app refuses is sent one time through the browser. After a redirect, the shell key says that it is another app, because the base path is in it. When the user has gone to another region before the refusal came, the script sends the post with `fetch` in place of the browser and does not show the answer: decision 21 promises that the server gets the post, and the page that the user went to stays. When the user has left the document by then, the post is not sent.
    - On a page without `data-weave-shell`, the form script stays as it is, apart from the fix of step 1.

### Without this feature

23. **An app that does not write the attribute gets the same bytes:** the same HTML, the same form script and the same browser package. Only the fix of step 1 changes the form script, and that is not a part of this feature. The server looks for the attribute only when it writes a `<main>`.

### Prefetch

24. **Prefetch is not in this work.** A page of Weave is made for each request, so a prefetch costs the server a page that nobody may read. A page of a signed-in user has `cache-control: no-store` ([ADR 0020](0020-sessions-and-signed-cookies.md)), so the browser would not keep it, and the script would need a store with rules for its age. It can come later as an attribute of a link, and nothing here is in its way.

## What it costs

The sizes are from a throwaway script with all decisions above for the browser, written like the form script. It is not in the repo.

| Text of the script | Raw | gzip |
|---|---|---|
| Forms, before step 1 | 4,022 | 1,795 |
| Forms and links | 8,002 | 3,328 |
| Links alone, with `enhance_forms(false)` | 6,766 | 2,865 |

- The form script had 4,052 bytes after step 1, and 4,093 of its limit of 4,096 with the corrections for Firefox, and each page without the attribute has it. The other two texts were measured before that step.
- The script of step 3 had 9,438 bytes with forms and 7,056 without. The limit for the text with links was 9,216 bytes. What the reviews of step 3 found did not fit into it, so it is 9,728 bytes now, and a test holds it.
- With step 4 the script has 9,721 bytes with forms and 7,462 without. The late parts need about 570 bytes, and shorter names and two small functions for calls of the DOM made room for them. The next change to this script has to find room first. The corrections for Firefox ([issue 182](https://github.com/chrischeng-c4/weave/issues/182)) found it in semicolons that JavaScript does not need: 9,728 bytes with forms and 7,469 without, so no byte was left. The limit of 4,096 for the form script stays.
- For [issue 242](https://github.com/chrischeng-c4/weave/issues/242), shorter calls of the DOM in the part for forms made room first: 9,566 bytes with forms, with the same behavior. With the two corrections the script has 9,706 bytes with forms and 7,609 without. The form script went from 4,096 to 3,940 bytes, and had 4,093 then.
- For [issue 234](https://github.com/chrischeng-c4/weave/issues/234), shorter code made room again. The script has 9,718 bytes with forms and 7,500 without, and the form script had 4,093.
- For [issue 236](https://github.com/chrischeng-c4/weave/issues/236), the part for forms got shorter names again. The script has 9,718 bytes with forms and 7,500 without, as before, and the form script has 4,094.
- The answer to a click is the whole page, with its head, shell and script. Only the region is used.
- The server hashes some short texts for each marked page, and checks the session cookie one more time.
- How much time a soft navigation saves was not measured. It depends on the size of the WebAssembly and on the shell.

## What was checked

| Claim | How |
|---|---|
| Which islands a swap unmounts and mounts, the bytes of the form script, the signature of a layout | In the code: `crates/weave-view/src/dom.rs`, `crates/weave/src/forms.rs`, `crates/weave/src/app.rs` |
| `popstate` on a click to a fragment | [HTML](https://html.spec.whatwg.org/multipage/browsing-the-web.html#scroll-to-fragid), and Chrome 159 |
| A `fetch` hides the fragment of a redirect | [Fetch](https://fetch.spec.whatwg.org/#dom-response-url) |
| `aria-busy` outside a live region | [MDN](https://developer.mozilla.org/en-US/docs/Web/Accessibility/ARIA/Reference/Attributes/aria-busy) |
| Late parts, step 4: both fallbacks, each part with its island and styles, the scroll position after Back, a click and Back during the parts and what the server drops, a browser without `Response.body` | The browser tests in `examples/events/tests/browser/links_late.rs`, in Chromium and in Firefox |
| A click, Back, Forward and Back after a reload with their scroll positions, an entry of a fragment and one of an island, a click and a fragment while Back waits, a fragment while a click waits, Back to a page that is gone and then Forward, a newer click, a fragment on another page, another frame, a redirect, a 404, a CSV, Meta and click, late parts, a `<style>` and a script in the region with and without a policy, `beforeunload` | Chrome 159, headless, with the throwaway script and a small server without Weave |

Not checked:

- Firefox and Safari, for the throwaway script. Safari also for the late parts. The versions come from the MDN data.
- A real screen reader.
- The throwaway script together with Weave: islands, an event stream, the base path and a form. The frame was a fixed text there. The issues below test them.
- Whether Google Analytics counts a soft navigation as a page view.

## Left out

- **Forms with GET,** for example a search. They load a whole page as today. The same code can take them later.
- **A function `navigate` for islands, and a signal of the address.** `click()` on a link and the event `weave:after-swap` do it for now.
- **More than one region,** and layouts inside the region that stay.
- **View transitions,** and a progress bar of Weave.
- **A copy of a page for Back,** and prefetch (decision 24).

## Consequences

- The document lives longer. A listener on the document or the window that an island adds without `on_cleanup` stays, and with it what it holds.
- `shared_signal` keeps the data of one user until a whole page load. Let a sign-out lead to a page with another shell name. An app without `App::sessions` also puts the user into the frame (decision 5).
- A new value in the session makes the next click, or the redirect after a form, load the whole page. Do not keep in it what changes often. Put a message that is shown one time into a signed cookie of its own.
- The component styles of earlier pages stay. Two components with the same name for `@keyframes`, `@font-face`, `@layer`, `@property` or a custom property at the root can now meet, and the one that came last wins. Give these names the name of the component. An added style also comes after each `<style>` of the page ([ADR 0023](0023-component-styles.md)), so the order can differ from the one of a whole page load. An enhanced form has both effects today.
- An inline script that counts page views runs one time for each whole page.
- Back shows new data and starts the islands of the region again. **A form that is half filled is empty after a click and Back,** when no `beforeunload` handler warned. Today the back/forward cache of the browser can bring the page back with its text and its state.
- The headers of an answer that is swapped in have no effect on the document, for example a `permissions-policy`. Its cookies are set. A page that needs other headers needs another shell name. This also holds for a policy or a session cookie that a middleware sets, which Weave does not see.
- A marked page that sets its own `content-security-policy` must allow the script itself, as for the form script today. Otherwise the browser blocks it and reports that, and links and forms work as without JavaScript.
- Middleware sees `sec-fetch-mode: cors` and `sec-fetch-dest: empty` for a click, and not `navigate` and `document`.
- When the user reloads a page that the server gives without the script by then, Back and Forward to the other entries of that document change only the address. This happens with the form script today too.
- A fragment in the target of a redirect is lost, because `fetch` does not show it. After a redirect the script keeps the fragment of the link.
- A click that ends in a download or in status 204 drops the answer to a form that is on its way, although the page stays. CSS `:target` does not follow a soft navigation.
- When a user sends a post, clicks a slow link and sends another form before the link answers, both posts are on their way and both answers are shown. The first can arrive last and replace the second.
- **The focus is chosen at the swap** (decision 18). An `<h1>`, a field with `aria-invalid` or `autofocus` that comes in a late part does not get it. When the focus is inside a fallback that a part replaces, the document has it again.
- A click on a link aborts the late parts at once (decision 21). When that click then brings no other region, the fallbacks stay: a form that is sent before the answer is there and fails, or a download from a link without `download`. The same holds when the connection breaks. A link of the shell that comes after `<main>` or in a late part then keeps its `aria-current`.
- When the answer is complete, the script reads `aria-current` (decision 12) also from the links of the parts of the region that are still in the answer. A link of the shell whose address is not in the shell of the answer, or is there only in a late part that comes after one of the region, can so take the one of a link in the region.
- A drag of the scrollbar of the window fires no event in the page. After Back to a page with `<Suspense>`, the next late part then sets the saved position again (decision 17).
- A drawer in the shell stays open. When it is a modal `<dialog>`, the region cannot take the focus. Close it at `weave:before-swap`.
- A link that starts a download, or a GET with an effect, needs `download` or `data-weave-reload`, or the server can run it twice.
- A script in a late part does not run after a soft navigation. A stylesheet, a `<style>` or a script in a late part is also not in the frame, and a late part does not take the frame away: the frame is sent before it. When the same content is ready at once, it counts. A fallback is the other way round: it is in the first part only when its boundary waits, so a stylesheet, a `<style>` or a script in it counts then, and not when the content is ready at once or `App::streaming` is off. In both cases the frame depends on the speed of the server. Put these elements into the layout.
- The shell key and the frame differ for each session, also in a page that was the same for each user. The session is in them only as an HMAC, so who reads the page cannot test a guess of the value without the signing key. Servers that share the sessions need the same `Sessions::new` key: while they differ, for example in the middle of a change of the key, a click can load the whole page. A page with a session has `cache-control: no-store`. Do not mark a page that sets a public `cache-control` itself and is sent to users with a session, because a cache would give the frame of one user to another.
- A script with a `nonce` that differs for each request gives each page another frame, so each click loads a whole page.
- A static export works in the same way: the frame is in its files.

## The steps

Possible issues, in this order. Each one starts with its tests. 1 needs nothing. 3 needs 1 and 2. 4 and 5 need 3.

### 1. A link inside the page does not load it again

A bug of today, also without this ADR.

- [ ] On a page with an enhanced form, a click on `#notes` scrolls and does not load the page. Back from it does not either.
- [ ] Back after a post to another route still shows the page before.
- [ ] A decision for the form script: when Back loads a page that has no script any more, Forward must show the right page. Decision 15 has the way. The script has 74 bytes left, so this can become an issue of its own.

### 2. The frame

Built. It is only the server side: two attributes on the marked `<main>`, and the rule for `weave-island` of decision 5. The script and the policy of decision 4 come with step 3.

- [x] Native tests for each item of decisions 5 and 6: a change of it changes the frame, or takes it away. The content of the region, the metadata, `aria-current`, the props of an island in the shell, a first island, a boundary, and streaming or not do not change it, also under strict style attributes.
- [x] The attribute in an island and in a late part does nothing, and the server says so.
- [x] The HTML of a page without the attribute is the same as before, byte for byte.

### 3. The links

- [ ] A click between two routes changes `<main>`, the address, `<title>`, `aria-current` and the component styles, and `window_is_marked` stays true.
- [ ] An island in the shell keeps its state, and its `event_source` keeps its connection: the server sees one. The islands in `<main>` run `on_cleanup`, and the new ones hydrate.
- [ ] Back and Forward show the right page, address and scroll position, also in an inner scroll element and after a reload.
- [ ] Back to an entry of a fragment that belongs to another region loads that region. Back inside one region loads nothing, also for an entry of an island that keeps the mark. An entry of an island with another query and no mark loads the region.
- [ ] Back to a page that was deleted shows the 404 page, and Forward then shows the right page. The same holds when the two addresses differ only in the fragment. From the 404 page, one more Back shows the page before it, in both cases.
- [ ] JavaScript off, `data-weave-reload`, `download`, `target`, a modifier key and another origin: the browser navigates.
- [ ] Another frame, an answer that is not HTML, a lost connection and the time limit end in a whole page load.
- [ ] Each row of decision 21 without late parts, and a login through a form as in decision 22, from a login page with a name of its own, also when that page has no frame.
- [ ] A post without a redirect does not change the shell key that the script compares with.
- [ ] A `beforeunload` handler that objects, in each of the three ways, stops a click and Back when the user stays. The address is then the one of the content. After the user leaves with Back, one more Back does not return to the page just left.
- [ ] A post with a redirect after a new deployment shows its message, and the next click loads the whole page.
- [ ] Another session in a second tab: the next click in the first tab loads the whole page, and so does a form there that redirects.
- [ ] A form that redirects to a page without the attribute loads that page as a whole.
- [ ] The focus rules of decision 18, by click and by keyboard, also for a link with a fragment.
- [ ] All of it under `base_path` and `base_path_nested`, and with `Csp::strict_style_attributes`, without a violation.
- [ ] The size of the script has a test. The script sets attributes, and not properties such as `ariaBusy`, which Firefox has only from version 119.

### 4. Late parts

Built.

- [x] A click to a page with two slow boundaries shows both fallbacks at once, then each part, with its islands and styles.
- [x] Back to such a page ends at the saved scroll position, unless the user scrolled.
- [x] A click during the late parts aborts the answer, and the server drops the futures.
- [x] It works in Firefox. When a browser cannot do it, the script waits for the complete answer there.

### 5. An example and the guide

- [x] An example has a shell with an event stream, a menu, three routes and a login page: [`examples/console`](../../examples/console).
- [x] The README says what belongs into the shell, and lists the consequences above for an app: [Soft navigation](../../README.md#soft-navigation).
- [ ] The checks run in Firefox, and by hand in Safari and with one screen reader. The results are in [`docs/operations/`](../operations/soft-navigation-checks.md). The browser tests of the example run in Firefox; the checks by hand are not done yet.

## Choices of the maintainer

Only the choices that an app sees. The maintainer took the first way in each case on 2026-12-24.

| Choice | Accepted | The other way |
|---|---|---|
| **A. How an app turns it on** (decision 1) | `data-weave-shell="name"` on `<main>` | `App::enhance_links(true)`, as the issue suggests. It looks like `enhance_forms`, but a login page needs a mark of its own, and a forgotten one shows it inside the old shell. |
| **B. A page with `<Suspense>`** (decision 14) | Fallbacks at once, then the parts | Wait for all of it. Step 4 goes away, and a page with slow data feels slower than today. |
| **C. Work that is not saved** (decision 19) | Ask the `beforeunload` handlers that an app has | A new event. It is cleaner for handlers that do other work, but an app that does not know it loses the warning. |
| **D. A new version on the server** (decision 9) | The next click loads the whole page | Swap anyway, and leave the reload to the app with `new_version`. The shell keeps its state, but a new island can fail in the old WebAssembly. |
