# ADR 0033: one locale for the server and the islands

Status: proposed (2026-12-25, [issue 173](https://github.com/chrischeng-c4/weave/issues/173), epic [168](https://github.com/chrischeng-c4/weave/issues/168)). Nothing of this is built. No app needs a translation soon, so the work has a low priority.

## Context

- Weave sets no `lang` and no `dir`. A layout writes `<html lang="en">` by hand, and a layout does not get the request.
- An island gets only its props. There is no context that a page gives to its views. An app can pass the locale and the texts as props today.
- The [hydration](0012-true-hydration-and-v04-reactivity.md) does not compare a static text. When the server and the island have two languages, the page keeps the text of the server and says nothing. A text in a closure gets the value of the browser. So a mix of languages is silent.
- A page has no `cache-control` and no `vary`, except when it belongs to a session or a post. A cache in front of the server can give one language to everybody.
- The case that shaped this ADR: a large app whose whole page is one island. Almost all of its text is in that island. So a translation on the server alone does not help.

## If this waits

Waiting makes nothing in Weave harder: every part below is new and opt-in. Keep these points from now:

- **In Weave.** The attributes of `<html>` stay in the frame and the shell key of [soft navigation](0031-soft-navigation.md). A new text that a user reads can be replaced by the app. A page gets no public cache by default.
- **In an app.** Make each visible text through one function, and in an island write it as a closure: `{move || text("cart.title")}`. Do not format a date or a number for the first render with the settings of the server. Give each error of a server function a stable code.

## Decisions

### 1. Weave carries the locale and the texts. It does not format them

Weave chooses one locale for each request, writes it into the document, and gives it to views and islands. It can also carry one **catalog** for each locale: a text that Weave does not read. The app parses it with the crate that it likes: JSON with `serde_json`, or Fluent. Weave adds no message syntax, no plural rule and no date format.

| Way | Checked by the compiler | Texts in the WASM | Cost and risk |
|---|---|---|---|
| Texts compiled in: `typed-i18n` 1.0.0, `rust-i18n` 4.2.4, or a macro of Weave | keys and, with some, arguments | all locales | The WASM grows with each language. `rust-i18n` has a global locale, so a server must pass the locale in each call |
| **The server sends the catalog of one locale** (chosen) | no: a test of the app checks the keys | none | The app parses at run time |
| Weave builds on Fluent (`fluent-bundle` 0.16.0) | no | none, with this delivery | Weave has to keep a parser and its API. The plurals come from `intl_pluralrules` 7.0.2 (2022, CLDR 36) |
| ICU4X 2.4, or MessageFormat 2 with `mf2` 3.0.0 or `message-format` 0.2.0 | `mf2`: yes | per locale | ICU4X is parts, not a catalog. The two others are some weeks old, and the views of `mf2` are for Leptos |

The versions are those of crates.io on 2026-12-25. None of them was built for this ADR, so their WASM sizes are not known here. The author of `mf2` [measured](https://github.com/EvanCarroll/rust-mf2/blob/main/bench/fluent-ab/SNAPSHOT.md) 18,853 bytes of Brotli for each more locale with `leptos-fluent`, which compiles the texts in, for 1,600 messages.

The library crates of Fluent, ICU4X and `typed-i18n` are not tied to a web framework. `leptos_i18n`, `leptos-fluent` and `dioxus-i18n` are.

### 2. The order: the app, the cookie, `Accept-Language`, the default

1. The resolver of the app, when it gives a supported tag, for example from the account of the user. It gets the `PageRequest`, so it can also read a path parameter.
2. The cookie `weave-locale`.
3. `Accept-Language`: the ranges by their weight ([RFC 9110](https://www.rfc-editor.org/rfc/rfc9110#section-12.5.4)), each one with the [lookup of RFC 4647](https://www.rfc-editor.org/rfc/rfc4647#section-3.4), so `en-US` finds `en`. A range with `q=0` and `*` are skipped.
4. The default.

The lookup cuts a tag from the end. It does not know that `zh-TW` is written in `zh-Hant`. So a locale has **aliases**.

No URL needs a language. An app that wants one URL for each language uses a route such as `[lang]` and reads it in the resolver.

### 3. Only a tag of the app leaves the resolver

A header, a cookie and the answer of the resolver are input. Weave compares them, without case, with the tags and aliases of the app, and gives the tag of the app. So no text of a request reaches HTML, a header, a path or a log. An unknown or a broken value is skipped without a message. Weave reads at most 32 ranges, and no tag of more than 35 characters. `App::locales` panics at the start for a tag that has another character than ASCII letters, digits and `-`.

### 4. The document says the locale, and both sides read it there

- With `App::locales`, Weave sets `lang`, `dir`, `data-weave-locale` and, with a catalog, `data-weave-catalog` (a hash of it) on `<html>`. They replace what a layout or a `Head` wrote there. A page without `<html>` is rendered in the default locale, and the server reports the route one time.
- The island reads `data-weave-locale`, not `lang`: a translator of the browser changes `lang`.
- The catalog of the locale is in `<script type="application/json">`, as a JSON string with `<` written as `\u003c`. The browser does not run it. So an island has it before it hydrates, without another request.

The attributes of `<html>` are in the frame of soft navigation, so a link to a page with another locale or catalog loads a whole page. No change is needed there.

On the server, `weave::locale()` and `weave::catalog()` work in the whole task of the request: the page function, the layouts, components, islands, the late parts of `<Suspense>` (they run in another task, and Weave sets the value there again), server functions, and the 404 and error pages. They do not work in a task that the app spawns. This is wider than the render call, because a page function and its components run before it.

### 5. A cache gets no page to share

With `App::locales`, each answer of a page or an action, also a redirect, the 404 page and the error page, gets:

- `content-language` with the tag;
- `vary: cookie, accept-language`, added to the `vary` of the page;
- `cache-control: private, no-cache`, when nothing else set one.

`vary` alone is not enough. [Cloudflare](https://developers.cloudflare.com/cache/concepts/cache-control/) does not use it for this without a setting. [Google Cloud CDN](https://docs.cloud.google.com/cdn/docs/caching) does not keep such a response without one. [CloudFront](https://docs.aws.amazon.com/AmazonCloudFront/latest/DeveloperGuide/header-caching.html) takes the header out of the request without one. A page that sets a public `cache-control` itself must give the CDN a key with the locale.

A static export sends no cookie and no `Accept-Language`, so it has the default locale, and it gets none of these headers. With `[lang]` routes and `StaticSite` entries, the resolver gives each file its language.

For search engines, one URL with a chosen language has no `hreflang`, and a crawler that sends neither header nor cookie reads the default. An app with one URL for each language writes `canonical`, `alternate` and `locale` of [`Metadata`](0004-seo.md) as today.

### 6. A change of the language loads the page again

A form posts the choice, the action sets the cookie and redirects, and the next request has the new language. The form has `data-weave-reload`: an enhanced form replaces only `<main>`, so the shell and the catalog would keep the old language. For the same reason, the form script loads the whole page when the answer has another locale, for example after a change in another tab. The script has a limit of 4,096 bytes. When this check does not fit, the choice goes back to the maintainer.

**A reload loses unsent text and chosen files.** A script cannot fill a file input again. An app with such a form waits with the switch, or saves its draft first.

A switch without a reload is not in the first version. It can be added later as `weave::set_locale`, which gets the other catalog and keeps the islands. It changes only text in closures, which is why [If this waits](#if-this-waits) asks for them.

### 7. Dates, numbers and plurals

The first render must come from the same Rust code on both sides. The server has no `Intl`, two CLDR versions can give two texts, and the server does not know the time zone of the browser.

- **Plurals** in the first render: the app uses one Rust crate on both sides.
- **Dates with the time zone of the browser:** the server renders a form without a zone, or nothing. After the mount, the island formats with `js_sys::Intl`, which adds no locale data to the WASM.
- **Weave builds none of these.**

### 8. An app without locales pays nothing

Only `weave::locale()` and `weave::catalog()` reach the browser code of this ADR. The generated start function does not call them. The checks:

- CI searches the WASM of an example without locales for `data-weave-locale` and finds nothing. It finds it in the example with locales, so the search works.
- The pull request compares the WASM of an example with an island, built from `main` and from the branch on one machine at one path. The bytes are equal. The [Lighthouse limits](0027-lighthouse-check.md) have a margin of 10 %, so they cannot show this.
- A native test compares the response of an app without `App::locales` with the one of before.

## The public API, as a draft

```rust
// src/main.rs, on the server. The catalogs are not in the WASM.
let app = my_app::app().locales(
    Locales::new(Locale::new("en").catalog(include_str!("../locales/en.json")))
        .add(
            Locale::new("zh-Hant")
                .alias("zh-TW")
                .alias("zh-HK")
                .catalog(include_str!("../locales/zh-Hant.json")),
        )
        .add(Locale::new("ar").rtl())
        .resolve(|request| request.session::<User>().map(|user| user.locale)),
);
```

```rust
// Code of the app, for both sides. weave::catalog() is Option<&'static str>.
fn text(key: &str) -> String {
    // Parse weave::catalog() one time for each weave::locale().
}

#[island]
pub fn Cart() -> View {
    view! { <h1>{move || text("cart.title")}</h1> }
}
```

```rust
// The action of the switch. weave::locale() is Option<&'static str>.
pub async fn action(request: PageRequest) -> PageResult {
    let tag = request.form("locale").unwrap_or_default();
    PageResult::Redirect("/settings".into()).cookie(Cookie::new("weave-locale", tag))
}
```

A value of an argument goes into a view as any text does, so the renderer escapes it. `PageRequest::locale()` gives the same as `weave::locale()`.

## Not in the first version

- A message syntax, typed keys, plural, number and date formats.
- A switch without a reload.
- Routes, `hreflang` and `og:locale` that Weave makes from the locales.
- A manifest in more than one language.
- A translation of the texts of Weave and `weave-surface`: the built-in 404 and error pages, "This part could not be loaded.", the messages of server functions and the default labels of components. An app has its own 404 and error pages, and passes the labels that have an option. A code field in `ServerFnError` is a separate question.
- Two catalogs for one page, or a catalog in a hashed file. Each page carries the whole catalog of its locale.

## Issues and their acceptance criteria

They are sub-issues of [#168](https://github.com/chrischeng-c4/weave/issues/168) and are opened when the maintainer starts the work.

**A. The server chooses the locale** (decisions 2 to 5)

- [ ] Native tests: each step of the order, an alias, the lookup, weights and `q=0`, and unknown, broken and too long values.
- [ ] A test sends a tag with markup and a line break. It is in no part of the response.
- [ ] `<html>` has the attributes on a page, a 404 page and an error page, and they replace those of the layout.
- [ ] `weave::locale()` is right in a page function, a component, an island and a late part, with two requests at the same time.
- [ ] The headers of decision 5 are there, a `cache-control` of the page wins, and an export has none of them.

**B. The island has the same locale and catalog** (decisions 1, 4 and 8)

- [ ] An example has two locales. In Chromium, for each one, the text of the island is the same before and after hydration, and the nodes are the same nodes.
- [ ] A catalog and an argument with `</script>` and markup show as text.
- [ ] The three checks of decision 8.

**C. A change of the language** (decisions 6 and 7)

- [ ] In Chromium, with and without JavaScript, a choice changes the server text and the island text on the next page.
- [ ] An enhanced form whose answer has another locale does not leave two languages on the page.
- [ ] The README shows the switch, a date in the time zone of the browser, and the cache and search rules.

Weave logs no warning for a difference in hydration, so the criterion "zero hydration mismatch warnings" of issue 173 is tested as the first line of B.

## Consequences

- Each page of an app with a catalog is larger by the catalog.
- A page of an app with locales is not in a shared cache without a setting of the app.
- A wrong key shows at run time. The app tests its catalogs.
- After a new version, an island of an old page can lack a text of a new answer to a form. The next whole load ends that ([ADR 0026](0026-new-version-signal.md)).
