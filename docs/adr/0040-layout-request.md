# ADR 0040: a layout can take the request

Status: accepted (2026-12-28, [issue 239](https://github.com/chrischeng-c4/weave/issues/239), epic [168](https://github.com/chrischeng-c4/weave/issues/168))

## Context

Until v0.27.0, a layout had the fixed signature `fn(View) -> View` and did not receive the request.
A menu in `_layout.rs` could not:

1. run under a [base path](0010-base-path.md), because `request.href(...)` was unavailable;
2. write `aria-current="page"` on the link for the current page, which [soft navigation](0031-soft-navigation.md) copies from the server response;
3. show who is signed in from `request.session()`.

Apps had to wrap each page by hand in a shell function that took `&PageRequest`, as `examples/console` did.
A page that forgot the call lost its menu and shell.

## Decisions

1. **A layout can take `&PageRequest` as a second value.** Existing layouts with one value keep working without any change.

   ```rust
   // As before: no change
   pub fn layout(page: View) -> View { … }

   // Or, when the layout needs the request
   pub fn layout(page: View, request: &PageRequest) -> View {
       let links: Vec<View> = MENU.iter().map(|&(path, name)| {
           let current = if request.path() == path { "page" } else { "false" };
           view! { <li><a href=request.href(path) aria-current=current>{name}</a></li> }
       }).collect();
       view! {
           <html lang="en">…<nav><ul>{links}</ul></nav>
               <main data-weave-shell="console">{page}</main>…</html>
       }
   }
   ```

   `weave-build` does not inspect the signature of `layout`.
   The Rust compiler selects the form.

2. **`request.path()` matches what the page sees.** It excludes the base path. A layout calls `request.href(path)` to build links and form actions under a subpath.

3. **Keep `App::layout` and `App::page` unchanged.** A generic `App::layout` breaks untyped closures such as `.layout(|page| …)`, and `.page(…, &[])` has nothing to infer from.

4. **Add `weave::Layout`, `App::layout_with` and `App::page_with`.**
   - `weave::Layout` holds either `fn(View) -> View` or `fn(View, &PageRequest) -> View`.
   - `App::layout_with` takes a `Layout` (through the `IntoLayout` trait, with one implementation for each function signature).
   - `App::page_with` takes a slice of `Layout` values.
   - `weave-build` emits `.layout_with(...)` and `.page_with(...)`.
   - A function with the wrong signature fails to compile with a message that names both forms.

5. **The layouts receive a reference to the request copy that `html()` already has.** The server already cloned the request before this change; calling layouts adds no extra clone. Layouts run only on the server; the browser (`hydrate`) target adds nothing.

6. **A layout stays synchronous, and panic behavior stays the same.** It is not `async` and cannot load data. Data for the shell comes from the session or an island.

   Since [issue 273](https://github.com/chrischeng-c4/weave/issues/273), a panic in a layout or in an island outside `<Suspense>` becomes the error page instead of unwinding the request task.

7. **Effect on each part:**
   - **Nested layouts:** each layout receives the same `&PageRequest`, and the two forms can be mixed on the same page.
   - **404 and error pages:** the root layout receives the request that failed. `request.path()` is the requested address, so a menu link is current only when that address is in the menu.
   - **Actions:** the layout receives the request of the POST. As in a page, a session cookie that the action just set is not in it yet.
   - **Static export (`StaticSite`):** the layout receives the export request, with the path of the page and without cookies.
   - **Streamed pages:** no change. The layout runs before the first byte, as before.
   - **Soft navigation:** no change to the script. The shell stays and only `aria-current` follows. The rule from the guide stays: do not put page-specific content in the shell. The session is already part of the frame, so another user loads a whole page.
   - **Caching:** a response to a request with a session already sends `cache-control: no-store`, whoever reads the session. That stays.

## The ways that were compared

| | A. The request (`&PageRequest`) | B. Functions that know the request, such as `weave::href` | C. A small struct (`path` + `href`) | D. As today (wrapper called by each page) |
|---|---|---|---|---|
| Existing layouts `fn(View) -> View` | No change | No change | No change | No change |
| Menu with `href` and `aria-current` | Yes | Yes | Yes | Yes, but a page can forget the call |
| "Signed in as …" from the session | Yes, `request.session()` | Only with other helpers | No | Yes |
| New things to learn | None: it is the type a page has | A second way to read request data | A new type | None |
| Testing a layout | Pass a request | Needs a render context | Pass a value | Pass a request |

Option A was chosen (maintainer decision, 2026-12-28).
It reuses the type that pages already take, and it lets a shell show who is signed in.
Option B hides where the value comes from, and an island gives another answer in the browser.
Option C is too small as soon as the shell names the user.

## Consequences

- Layouts can build base-path-aware links with `request.href(...)`, mark the active link with `aria-current="page"`, and read the session with `request.session()`.
- Apps with existing `fn(View) -> View` layouts keep compiling without edits.
- `weave-build` emits `layout_with` and `page_with`, so apps compiled with a newer `weave-build` need the matching `weave` version.
- No inline script changes and no extra code in the browser (`hydrate`) build.

## Not in this work

- A helper for matching the current section (for example, `/reports/2026` under "Reports"). That stays a decision of the app.
- `async` layouts or data loading inside layouts.
- Ambient / context-based request getters.
