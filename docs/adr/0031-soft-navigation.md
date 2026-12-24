# ADR 0031: soft navigation for links

Status: proposed (2026-12-24, [issue 170](https://github.com/chrischeng-c4/weave/issues/170), epic [168](https://github.com/chrischeng-c4/weave/issues/168)). Nothing is built. The maintainer accepts it first: see [Choices for the maintainer](#choices-for-the-maintainer).

## Context

A click on a link loads a whole page. In a console with many screens, each click ends the event stream of the shell, closes an open drawer and starts the WebAssembly again.

An enhanced form does not have this problem. Its script replaces only `<main>`, and the islands outside of it go on ([ADR 0011](0011-server-functions-and-progressive-forms.md)). This ADR gives links the same way, for an app that asks for it.

In this text, the **region** is the `<main>` that is replaced, and the **shell** is all that is around it.

### What exists today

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

`popstate` also has a bug today. A click on a link to a place in the same page, such as `#notes`, fires `popstate` too. So a page with an enhanced form loads again on such a click. This was seen in Chrome 159 with the script of today. It needs a fix in any case: see [step 1](#1-a-link-inside-the-page-does-not-load-it-again).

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

That is all. The links stay plain links. Between two pages with the shell `console`, a click replaces `<main>`. A login page without this attribute, or with another name, loads as a whole page.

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
   - The attribute counts on the first `<main>` of the first part of a page. Inside an island or a late part it does nothing, and the server reports it on the standard error stream.

| Option | Why not, or why |
|---|---|
| `App::enhance_links(true)` alone | One switch for the app, like `enhance_forms`. But the script cannot know that the login page has another shell. It would put the login form into the console, with the menu of the user who is signed out. |
| The switch, and an attribute for the pages with another shell | Safe only when nobody forgets the attribute. |
| A mark on each link, or on a `<nav>` | An app can start small. But a link in the content needs the mark too, and it does not say anything about the shell of the target. |
| **The name of the shell on `<main>`** | One attribute in one place. When it is missing, the page loads as today. |

2. **`data-weave-reload` on a link, or on an element around it, leaves the click to the browser.** On a form it still counts only on the form itself.
3. **The script takes a click when all of this is true.** Otherwise the browser does what it does today.
   - It is the main button without Ctrl, Meta, Shift or Alt, and no handler called `preventDefault`. A handler of an island runs first.
   - The element is an `<a href>`, with no `download` and with no `target`, or `_self`.
   - The address has the same origin and is inside the base path ([ADR 0010](0010-base-path.md)), which the script reads from `<meta name="weave-base-path">`.
   - It is not a link to a place in the same page. The browser scrolls there itself.
   - `element.click()` on a link counts too, so an island can navigate with a link.
4. **The script is inline, and its text is the same on each marked page,** so `Csp` has one more hash and no new source. It holds the code for links and, with `App::enhance_forms`, the code for forms: a page that a click brings can have the first form. For the same reason, such a page in an app with islands has the policy of a page with a form: the hash of the loader and `'wasm-unsafe-eval'`. The attributes of the `<script>` element carry the two texts that differ, the frame of decision 5 and the loader.

| Option | Why not, or why |
|---|---|
| A file below `/_weave/` | The browser keeps it, and `script-src 'self'` allows it. But a page then waits for one more request before a click works, and the static export has one more file. An app does not see the difference, so this can change later. |
| **Inline** | The way of the form script. Each marked page and each answer is about 3 KB larger with gzip. |

### Which answer is swapped

5. **The server says which pages fit together.** It writes a **frame** on the script of each marked page: a hash of all that a swap cannot change. The script swaps an answer only when its frame is equal to the one of the page. The frame covers:
   - the name of the shell;
   - the attributes of `<html>` and `<body>`, for example the language, and a `<base>`;
   - each stylesheet, each `<style>` and each script that runs outside the region, without the component styles;
   - the text of the Weave script, the address of the browser package with its hash ([ADR 0017](0017-hashed-browser-package.md)), and the value of `App::version`, when there is one.

   So a page that brings its own stylesheet or script with `Head` loads as a whole page. The hash has only content in it, so two servers with the same build agree.
6. **A page has no frame, and no script, when a swap would show it wrong.** The browser then loads it, both when a click leads to it and when a click leaves it. The server reports it one time for each path.
   - Its region has a `<style>` or a script that runs. The policy of the first page stays for the life of the document, and it does not have the hash of that `<style>`. A script in a parsed document never runs. Data such as `application/ld+json` is not concerned.
   - It sets its own `content-security-policy`. The browser would go on with the policy of the page before.
7. **Everything else loads as a whole page:** an answer without a frame or with another one, an answer that is not HTML, no answer, and no complete region within 60 seconds. The limit is the one of an enhanced form, and it is longer than two times `App::timeout`. A shorter one would make the server do the work of a slow page twice.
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

9. **A new version is the reason for a whole page, and not for a swap.** The props of a new island do not have to fit the old WebAssembly. Such an island would stay without a function. This keeps decision 2 of [ADR 0026](0026-new-version-signal.md): Weave loads no page by itself, because the user asked for another page. What was typed into the shell is lost then, unless decision 19 applies. Without `App::version`, only a change of the browser package is found. While two versions run, a click can load the whole page more than once. `new_version` does not change.

### The swap

10. **The order.** The address changes, then `<title>` and the head, then the component styles, then `weave:before-swap`, the new `<main>`, `weave:after-swap`, the focus and the scroll position. So the islands see the new address when they start, as after a form.
11. **The head.** `<title>`, each `<meta>` with a `name` or a `property`, and `<link rel="canonical">` become those of the answer. An element that is equal stays. So the address that a phone shares and the `theme-color` are right. All other elements of the head stay, and a stylesheet or a script cannot differ (decision 5). The styles of components are added and never removed: their names do not collide.
12. **The shell stays as it is, with one exception: `aria-current` of its links.** For each link of the shell with the same `href` in the answer, the script takes the `aria-current` that the server wrote there. A link inside an island is left alone. Otherwise the menu would name the wrong page to a screen reader. All else that differs from page to page belongs into the region or into an island.
13. **While the answer is on its way,** the region has `aria-busy="true"`, and the app styles it. The browser shows no progress of its own for a `fetch`. Weave shows nothing.
14. **A page with `<Suspense>` shows its fallbacks at once.** The script swaps when it has the region and the frame, and does not wait for the end of the answer. Each late part then goes to its place with the two events, as on a page that streams ([ADR 0018](0018-streaming-suspense.md)). A part for a place in the shell is dropped.
    - The script writes the answer piece by piece into a document of its own (`createHTMLDocument` and `document.write`), so the parser of the browser finds the parts. In Chrome 159, a throwaway script swapped at once, and two parts came 0.6 and 1.2 seconds later in their places. Firefox and Safari were not tried.
    - When the connection breaks after the swap, the fallbacks stay, as on a whole page.

| Option | Why not, or why |
|---|---|
| Wait for the complete answer, as the form script does | Less code. But the page with slow data, for which an app wrote `<Suspense>`, would then be slower with this feature than without it. |
| **Swap first, then the parts** | The click feels as today or better. It is a [step](#4-late-parts) of its own, and until then the script waits. |

### Back, Forward and the scroll position

15. **Back and Forward load the region again, with GET,** by the same rules as a click. When an answer does not fit, the page loads again as a whole. An entry that a form made is the same.
    - Nothing is kept in memory. A copy of the old region would show old data, and its islands are gone.
    - When only the fragment changed, nothing is loaded.
    - An island can add entries of its own with `pushState`, for example for a tab. When Back leads to an entry that Weave did not mark, with the path that is shown now, the script leaves it to the island.
16. **The History API, and not the Navigation API.** `popstate` and `pushState` are what the forms use, and all browsers of Weave have them.

| | History API | Navigation API |
|---|---|---|
| Browsers ([MDN data](https://github.com/mdn/browser-compat-data)) | All that run the package of Weave | Chrome 102, Firefox 147, Safari 26.2. An older one loads whole pages. |
| Which clicks count, stop at a new click, scroll position | The script does it | The browser does it |
| When the address changes | When the answer is there | At the click. A click that is replaced by another one leaves an entry that was never shown (seen in Chrome 159). `precommitHandler` solves it from Chrome 141, Firefox 147 and Safari 27.3. |
| A redirect | `pushState` with the last address | `replaceState` stops the navigation that runs (seen in Chrome 159), so this also needs `precommitHandler` |

It is the better base when Safari 27.3 is old enough. The change would not be visible to an app.

17. **The scroll position.** After a click the region starts at its top, or at the element of the fragment. After Back or Forward it is where the user left it.
    - The script keeps the position of the region and of each element around it, because a console often scrolls in an inner element. It keeps them for each entry in `sessionStorage`, so they are there after a reload. Without the storage, the page starts at its top.
    - From the first soft navigation on, it sets `history.scrollRestoration` to `manual`: the browser would scroll before the content is there. When the page goes away it sets `auto`, so the browser restores a reload itself.

### Focus and screen readers

18. **After each soft navigation the focus goes to** the first element of the region with `aria-invalid="true"` or `autofocus`, else to its `<h1>`, else to the region. A screen reader then reads the heading, which says where the user is. Give each page an `<h1>`.
    - The focus moves when it was on the link, in the old region or nowhere. So it also leaves a link of the menu, which a form in the shell does not do. When the user is typing in the shell by then, it stays.
    - It does not scroll. Decision 17 does.
    - There is no live region that says the title. It would speak at the same time as the heading.

| Option | Why not, or why |
|---|---|
| Leave the focus on the link | A screen reader then says nothing, and Tab goes on in the menu. |
| A live region with the title, as some frameworks do | It works without an `<h1>`. But Weave adds a hidden element to each page, and the keyboard is still in the menu. |
| **The heading gets the focus** | The rule of an enhanced form after a change of the path. |

### What goes on, and what stops

19. **Work that is not saved is safe.** A soft navigation fires no `beforeunload`, so a page that warns the user would lose its warning. Before each one, the script sends a `beforeunload` event to the window itself. When a handler objects, it leaves the navigation to the browser, which asks the user as today. (Seen in Chrome 159, with `preventDefault` and with `returnValue`.) So an app writes nothing new.
    - At Back and Forward the address has changed already. The script then loads that page as a whole, and the browser asks. When the user stays, the address is the one of the other page until the next navigation.
    - A `beforeunload` handler that does other work, for example closes a connection, would run too. [MDN](https://developer.mozilla.org/en-US/docs/Web/API/Window/beforeunload_event) says to use it only for this question.

| Option | Why not, or why |
|---|---|
| Nothing, and the app handles clicks itself | An app that turns the feature on loses data without a word. |
| A new event of Weave that can be stopped | The app writes the question itself and must keep both events in step. |
| **The event that apps have today** | The browser asks, in its own words. |

20. **The islands follow the swap.** This is what the code does today for a form.

| Part of an island in the old region | What happens |
|---|---|
| `load` | Cancelled, and its request aborted, when its scope ends |
| `timeout`, `interval`, `debounce`, `event_source` | Ended with the scope |
| `write`, `write_each`, also with an upload | It goes on to its answer, and nobody is told ([ADR 0028](0028-loading-and-timers.md), decision 26). On a whole page load, the browser stops the request. |
| A request of the app's own | It goes on, unless `on_cleanup` ends it |
| `shared_signal` | It keeps its value. Today a click starts it again. |
| An island that the app mounted with `mount_islands_with_handles` | Not unmounted. The app does it, for example at `weave:before-swap`. |

   All of an island in the shell goes on: its state, stream, timers, loads and writes.

21. **The last action of the user wins.**

| While this runs | the user does this | What happens |
|---|---|---|
| A click waits for its answer | clicks another link, or goes Back | The first request is aborted. No entry is added for it. |
| A click waits | sends an enhanced form | The click is aborted, and the post goes on. |
| A click waits | clicks a link that the browser handles | The browser loads the page. |
| An enhanced form is on its way | clicks a link | The post is not aborted, so the server gets it. Its answer is not shown and does not change the address. The new page can send its forms. |
| A late part is on its way | clicks a link | The rest of that answer is aborted. |
| The first page still streams | clicks a link | Its late parts find no place and are removed ([ADR 0018](0018-streaming-suspense.md), decision 7). The server goes on with them. |

22. **A form on a marked page follows the same rules** for Back, for a newer navigation and for the frame. When a post leads through a redirect to a page with another frame, for example after a login, that page loads as a whole. Today it is put into the shell of the login page. An answer without a redirect is swapped as today, because the post cannot be sent again. On a page without `data-weave-shell`, the form script stays as it is, apart from the fix of step 1.

### Without this feature

23. **An app that does not write the attribute gets the same bytes:** the same HTML, the same form script with the same hash, and the same browser package. The server looks for the attribute only when it writes a `<main>`.

### Prefetch

24. **Prefetch is not in this work.** A page of Weave is made for each request, so a prefetch costs the server a page that nobody may read. A page of a signed-in user has `cache-control: no-store` ([ADR 0020](0020-sessions-and-signed-cookies.md)), so the browser would not keep it, and the script would need a store with rules for its age. It can come later as an attribute of a link, and nothing here is in its way.

## What it costs

The sizes are from a throwaway script with all decisions above for the browser, written like the form script. It is not in the repo.

| Text of the script | Raw | gzip |
|---|---|---|
| Forms, today and on each page without the attribute | 4,022 | 1,795 |
| Forms and links | 7,042 | 3,044 |
| Links alone, with `enhance_forms(false)` | 5,805 | 2,582 |

- The limit for the text with links is 8,192 bytes, and a test holds it. The limit of 4,096 for the form script stays.
- The answer to a click is the whole page, with its head, shell and script. Only the region is used.
- The server hashes some short texts for each marked page.
- How much time a soft navigation saves was not measured. It depends on the size of the WebAssembly and on the shell.

## What was checked

| Claim | How |
|---|---|
| Which islands a swap unmounts and mounts, the bytes of the form script, the signature of a layout | In the code: `crates/weave-view/src/dom.rs`, `crates/weave/src/forms.rs`, `crates/weave/src/app.rs` |
| `popstate` on a click to a fragment | [HTML](https://html.spec.whatwg.org/multipage/browsing-the-web.html#scroll-to-fragid), and Chrome 159 |
| A `fetch` hides the fragment of a redirect | [Fetch](https://fetch.spec.whatwg.org/#dom-response-url) |
| `aria-busy` outside a live region | [MDN](https://developer.mozilla.org/en-US/docs/Web/Accessibility/ARIA/Reference/Attributes/aria-busy) |
| A click, Back, Forward and Back after a reload with their scroll positions, a newer click, another frame, a redirect, a 404, a CSV, Meta and click, late parts, a `<style>` and a script in the region with and without a policy, `beforeunload` | Chrome 159, headless, with the throwaway script and a small server without Weave |

Not checked:

- Firefox and Safari, for all of this. The versions come from the MDN data.
- A real screen reader.
- The throwaway script together with Weave: islands, an event stream, the base path and a form. The issues below test them.
- Whether Google Analytics counts a soft navigation as a page view.

## Left out

- **Forms with GET,** for example a search. They load a whole page as today. The same code can take them later.
- **A function `navigate` for islands, and a signal of the address.** `click()` on a link and the event `weave:after-swap` do it for now.
- **More than one region,** and layouts inside the region that stay.
- **View transitions,** and a progress bar of Weave.
- **A copy of a page for Back,** and prefetch (decision 24).

## Consequences

- The document lives longer. A listener on the document or the window that an island adds without `on_cleanup` stays, and with it what it holds.
- `shared_signal` keeps the data of one user until a whole page load. Let a sign-out lead to a page without the shell.
- An inline script that counts page views runs once for each whole page.
- Back shows new data and starts the islands of the region again. Today a browser can show the old page with its state from the back/forward cache.
- The headers of an answer that is swapped in have no effect on the document, for example a `permissions-policy`. Its cookies are set. A page that needs other headers needs another shell name.
- Middleware sees `sec-fetch-mode: cors` and `sec-fetch-dest: empty` for a click, and not `navigate` and `document`.
- A fragment in the target of a redirect is lost, because `fetch` does not show it. CSS `:target` does not follow a soft navigation.
- A drawer in the shell stays open. When it is a modal `<dialog>`, the region cannot take the focus. Close it at `weave:before-swap`.
- A link that starts a download, or a GET with an effect, needs `download` or `data-weave-reload`, or the server can run it twice.
- A script in a late part does not run after a soft navigation.
- A static export works in the same way: the frame is in its files.

## The steps

Possible issues, in this order. Each one starts with its tests. 1 needs nothing. 3 needs 1 and 2. 4 and 5 need 3.

### 1. A link inside the page does not load it again

A bug of today, also without this ADR.

- [ ] On a page with an enhanced form, a click on `#notes` scrolls and does not load the page. Back from it does not either.
- [ ] Back after a post to another route still shows the page before.

### 2. The frame

- [ ] Native tests for each item of decisions 5 and 6: a change of it changes the frame, or takes it away. The content of the region, the metadata, `aria-current` and the props of an island in the shell do not change it.
- [ ] The attribute in an island and in a late part does nothing, and the server says so.
- [ ] The HTML of a page without the attribute is the same as before, byte for byte.

### 3. The links

- [ ] A click between two routes changes `<main>`, the address, `<title>`, `aria-current` and the component styles, and `window_is_marked` stays true.
- [ ] An island in the shell keeps its state, and its `event_source` keeps its connection: the server sees one. The islands in `<main>` run `on_cleanup`, and the new ones hydrate.
- [ ] Back and Forward show the right page, address and scroll position, also in an inner scroll element and after a reload.
- [ ] JavaScript off, `data-weave-reload`, `download`, `target`, a modifier key and another origin: the browser navigates.
- [ ] Another frame, an answer that is not HTML, a lost connection and the time limit end in a whole page load.
- [ ] Each row of decision 21 without late parts, and a login through a form as in decision 22.
- [ ] A `beforeunload` handler that objects stops the click when the user stays.
- [ ] The focus rules of decision 18, by click and by keyboard.
- [ ] All of it under `base_path` and `base_path_nested`, and with `Csp::strict_style_attributes`, without a violation.
- [ ] The size of the script has a test. The script sets attributes, and not properties such as `ariaBusy`, which Firefox has only from version 119.

### 4. Late parts

- [ ] A click to a page with two slow boundaries shows both fallbacks at once, then each part, with its islands and styles.
- [ ] A click during the late parts aborts the answer, and the server drops the futures.
- [ ] It works in Firefox. When a browser cannot do it, the script waits for the complete answer there.

### 5. An example and the guide

- [ ] An example has a shell with an event stream, a menu, three routes and a login page.
- [ ] The README says what belongs into the shell, and lists the consequences above for an app.
- [ ] The checks run in Firefox, and by hand in Safari and with one screen reader. The results are in `docs/operations/`.

## Choices for the maintainer

Only the choices that an app sees. This text follows the recommendation in each case.

| Choice | Recommendation | The other way |
|---|---|---|
| **A. How an app turns it on** (decision 1) | `data-weave-shell="name"` on `<main>` | `App::enhance_links(true)`, as the issue suggests. It looks like `enhance_forms`, but a login page needs a mark of its own, and a forgotten one shows it inside the old shell. |
| **B. A page with `<Suspense>`** (decision 14) | Fallbacks at once, then the parts | Wait for all of it. Step 4 goes away, and a page with slow data feels slower than today. |
| **C. Work that is not saved** (decision 19) | Ask the `beforeunload` handlers that an app has | A new event. It is cleaner for handlers that do other work, but an app that does not know it loses the warning. |
| **D. A new version on the server** (decision 9) | The next click loads the whole page | Swap anyway, and leave the reload to the app with `new_version`. The shell keeps its state, but a new island can fail in the old WebAssembly. |
