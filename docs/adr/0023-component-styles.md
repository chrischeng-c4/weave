# ADR 0023: styles per component

Status: accepted (2026-12-20)

## Context

An app had one stylesheet for all pages, or wrote `<style>` by hand. A component could not bring its own styles, and each page loaded the styles of all the others ([issue 114](https://github.com/chrischeng-c4/weave/issues/114)).

## Decisions

### In an app

```css
/* src/components/card.css */
.card { padding: 1rem }
.card .title { font-weight: 600 }
```

```rust
weave::styles!(style, "card.css"); // beside this source file

#[component]
pub fn Card(title: String, children: View) -> View {
    view! { <section class=style::card><h2 class=style::title>{title}</h2>{children}</section> }
}
```

1. **`styles!` makes a module with one constant for each class of the file.** The path starts at the folder of the source file. A class that the file does not have is a compile error. `pub` in front of the name makes the module public. `.card-title` is `style::card_title`. A class with the name of a Rust keyword is `style::r#type`. Two classes with one Rust name are an error, and so is a class that cannot be a Rust name, such as `.self`.
2. **To render a class is to use its file.** There is no list to keep and no element to add. A page that renders no `Card` has nothing of `card.css`.
3. **A class is a value of the type `weave::Class`, and counts when it is an attribute value:** `class=style::card`, a list `class=[style::card, "wide", open.then_some(style::open)]`, or a closure such as `class=move || if open.get() { style::open } else { style::closed }`. `view!` rewrites an array literal in `class=` into a list, because a Rust array has one type. Text that is made from a class, with `format!` or `to_string()`, has the name but does not load the file.

### What is separated

4. **Each class name gets a suffix:** eight hex digits of a SHA-256 over the name of the crate, the path of the file in it and its content, with `\r\n` read as `\n`. No absolute path goes into it, so each machine makes the same names, and the server build and the browser build too.
5. **Each selector must have a class of the file.** `h2 { … }` alone is a compile error, because it changes other components. A class inside `:not()` never counts: the selector matches what does not have it. A class inside `:has()` or `:nth-child(… of …)` is on another element or is a condition, so it counts only with `:global` beside it, such as `:global(body):has(.open)`, and only when each choice has one. A class in `:is()` or `:where()` counts when each choice passes this rule on its own, so `:where(.a, :global(h2))` is an error. A selector of a nested rule does not need a class, because it is inside its parent. `&` stands for that parent only inside a style rule: at the top level it is the root of the document, and does not count.

   `@scope` needs a root, and each selector of the root passes this rule. Then the rules inside are like nested rules: `@scope (.card) { img { … } }`. `@scope` without a root is an error, because its root would be the parent of the `<style>`. The limit after `to` does not need a class.
6. **`:global(…)` says that a part of a selector is not of this component.** Its classes keep their names. The selector must still have a class of the file outside `:global` and outside `:not()`. It takes one selector, and it cannot start with a type name right after another part.
7. The names of `@keyframes`, `@font-face`, `@layer`, `@property`, custom properties and ids are not changed.
8. **The macro reads the file with a CSS tokenizer (`cssparser`), not with a search in the text.** The dependencies are in the macro crate only.
9. **Compile errors, with the line of the CSS file:** `@import`, `</style`, a relative `url()` (in a page it would start at the URL of the page), an at-rule that weave does not know, an empty selector, a NUL character (the parser of the browser changes it, so the hash of the policy would not match), and CSS that is not complete.

### How the styles reach the page

10. **First part of a page:** one `<style data-weave-css="<id>">` for each used file, at the end of `<head>`, after the styles of the layout. Each one time, ordered by the id, so the order does not depend on the page. Without a `<head>` it is at the start of the document, and the parser moves it into the head. The policy gets the hashes the same way as for each `<style>`, so `Csp` needs no change.
11. **A late part of `<Suspense>`:** the policy was sent before, so a new inline `<style>` can be blocked. The `<weave-part>` carries the text of the files that the answer does not have yet in the attribute `data-weave-css`. The part script makes a `CSSStyleSheet` of each and adds it to `document.adoptedStyleSheets` before it moves the nodes. A sheet made by a script that the policy allows is not under `style-src`. The text of the script is the same for each part.
12. **The answer to an enhanced form:** the head does not change, so the form script adopts the files that the page does not have, from the `<style>` elements and the parts of the answer, before it changes the content. The script had 3577 of its limit of 3584 bytes, so the limit is now 4096 ([ADR 0011](0011-server-functions-and-progressive-forms.md)).
13. **An island:** the server sends the files for what it rendered. A class that appears later in the browser brings its file itself, if the page does not have it. A view that is built before it is shown, such as the children of `<Show>`, brings its file when it is built. Only the files that an island uses are in the WebAssembly file.
14. **One place in the page knows which files are there:** the object `window.__weaveCss` with the ids that were adopted, together with the `<style data-weave-css>` elements. The two scripts and the browser package read and write it. An id is recorded only after its sheet is added. The browser package also records the id of a `<style>` that it finds, so it searches one time for each file.
15. **The content arrives also without the styles.** When a browser has no constructable style sheets, or refuses a text, the part script still moves the nodes and the form script still shows the answer: the post has already happened. The function that adds a sheet never throws. The scripts use no syntax that is newer than what they had, because one unknown syntax stops the whole script, also for parts without styles.
16. **A static export** needs nothing more: the styles are in the page.

## Alternatives

- **A linked stylesheet for each file.** The browser would keep it, but a page with many components sends many requests, a late part would flash without styles, and the export would have to write the files.
- **A new `<style>` in a late part.** The policy of the response does not have its hash.
- **A list of styles per page, or a `<Styles>` element.** It can be wrong in both directions. The renderer already knows what it writes.
- **Scoping with an attribute on each element.** It changes the HTML of every element of a component, and `view!` would have to know which elements are whose.

## Consequences

- Without JavaScript, a late part is shown without the styles whose file was not in the first part.
- The styles are in each page, so a browser does not keep them by themselves. Large styles that all pages use are better in a file of `public/` with `asset` ([ADR 0022](0022-hashed-static-files.md)).
- An adopted sheet comes after all `<style>` elements in the cascade. So the sheet of a late part, of a form answer or of an island wins against a `<style>` of the layout with the same specificity, and a file in the first part does not.
- There is no order between the files of two components. Do not give one element classes of two files that set the same property.
- A class inside a component still selects what is below it, also the elements of a child component: `.card h2` reaches the `h2` of a child.
- A `url()` that starts with `/` is from the root of the host. The base path is not added to it.
- There is no nesting or variables beyond what browsers do, no preprocessor, no Tailwind and no minifying.
- `weave::render` gives the used files in `Rendered::sheets`, on the server only, and writes no `<style>`.
- A class cannot be a prop of an island, because it has no JSON form.
- The part script and the form script changed, so their hashes changed.
