# ADR 0033: one locale for the server and the islands

Status: accepted (2026-12-25, [issue 173](https://github.com/chrischeng-c4/weave/issues/173), epic [168](https://github.com/chrischeng-c4/weave/issues/168)). **Not implemented:** nothing of this is built. No app needs a translation soon, so the work waits until one does. The maintainer accepted the recommendation in each of the [four choices](#choices-of-the-maintainer).

## Context

- Weave chooses no `lang` and no `dir`. A layout writes `<html lang="en">` by hand; it can take the request since [ADR 0040](0040-layout-request.md), though Weave still picks no locale for it. A page can set the value of one request with `<Head><html lang="de"/></Head>`.
- An island gets only its props. There is no context that a page gives to its views. An app can pass the locale and the texts as props today.
- The [hydration](0012-true-hydration-and-v04-reactivity.md) does not compare a static text. When the server and the island have two languages, the page keeps the text of the server and says nothing. A text in a closure gets the value of the browser. So a mix of languages is silent.
- A page has no `vary` for a language, and it has a `cache-control` only when it belongs to a session or a post. A cache in front of the server can give one language to everybody.
- The case that shaped this ADR: a large app whose whole page is one island. Almost all of its text is in that island. So a translation on the server alone does not help.

## If this waits

Waiting makes nothing in Weave harder: every part below is new and opt-in. Keep these points from now:

- **In Weave.** The attributes of `<html>` stay in the frame and the shell key of [soft navigation](0031-soft-navigation.md). A new text that a user reads can be replaced by the app. A page gets no public cache by default.
- **In an app.** Make each visible text through one function, also the text of an attribute such as `placeholder` or `aria-label`. A signal holds a code and its arguments, not a made sentence: make the sentence where it is shown. Do not format a date or a number for the first render with the settings of the server. `ServerFnError` has a status and a message only, so put a stable code in the message of your own errors. Map the errors that Weave makes by their status.

Texts do **not** have to be in closures now. In the first version, both sides have the same language, so a static text is right. Closures are needed only for a later [switch without a reload](#6-a-change-of-the-language-loads-the-page-again). A large app can first move its texts into one function, and add closures when it wants that switch.

## Decisions

### 1. Weave carries the locale and the texts. It does not format them

Weave chooses one locale for each request, writes it into the document, and gives it to views and islands. It can also carry one **catalog** for each locale: a text that Weave does not read. The app parses it with the crate that it likes: JSON with `serde_json`, or Fluent. Weave adds no message syntax, no plural rule and no date format. So the app puts the values into a sentence (choice 1).

| Way | A missing text | Arguments and plurals | Texts in the WASM | Cost and risk |
|---|---|---|---|---|
| Texts compiled in: `typed-i18n` 1.0.0, `rust-i18n` 4.2.4, or a macro of Weave | `typed-i18n`: a fallback fixed at compile time. `rust-i18n`: a fallback locale, else the locale and the key | `typed-i18n`: checked arguments, no plurals. `rust-i18n`: not checked, no plurals | all locales | The WASM grows with each language. `rust-i18n` has a global locale, so a server must pass the locale in each call |
| **The server sends the catalog of one locale** (chosen) | the app decides, for example the key | the app's crate or code | none | The app parses at run time, and a test of the app checks the keys |
| Weave builds on Fluent (`fluent-bundle` 0.16.0) | the caller gets `None` | named arguments; plurals from `intl_pluralrules` 7.0.2 (2022, CLDR 37) | none, with this delivery | Weave has to keep the API of Fluent |
| `mf2` 3.0.0 or `message-format` 0.2.0 (MessageFormat 2) | both: the source language | checked through generated code; plurals | per locale | Both are new in 2026, and the views of `mf2` are for Leptos |
| ICU4X 2.4 | not a catalog | plurals, numbers and dates | data per locale | A part for one of the ways above |

The versions are those of crates.io on 2026-12-25. None of them was built for this ADR, so their WASM sizes are not known here. The author of `mf2` [measured](https://github.com/EvanCarroll/rust-mf2/blob/main/bench/fluent-ab/SNAPSHOT.md) 18,853 bytes of Brotli for each more locale with `leptos-fluent`, which compiles the texts in, for 1,600 messages.

`typed-i18n`, `rust-i18n`, Fluent and ICU4X are not tied to a web framework. `leptos_i18n`, `leptos-fluent` and `dioxus-i18n` are.

So a message with a named argument is work of the app. This is less than [issue 173](https://github.com/chrischeng-c4/weave/issues/173) asks for. A value of an argument goes into a view as any text does, so the renderer escapes it.

### 2. The order: the app, the cookie, `Accept-Language`, the default

1. The resolver of the app, when it gives a supported tag. It gets the `PageRequest`, so it can read a path parameter. It is not `async`: an account that needs a call is read by a middleware, and the resolver reads `request.extension`.
2. The cookie `weave-locale`.
3. `Accept-Language`: the ranges by their weight ([RFC 9110](https://www.rfc-editor.org/rfc/rfc9110#section-12.5.4)), each one with the [lookup of RFC 4647](https://www.rfc-editor.org/rfc/rfc4647#section-3.4), so `en-US` finds `en`. A range with `q=0` and `*` are skipped.
4. The default.

**The resolver wins over the cookie.** A resolver that reads the account of a user returns `None` when the account has no choice. When the account has one, the switch must write the account, not only the cookie.

Some apps send no login with a page request, for example when the browser holds a token. There the resolver cannot know the account, and the cookie decides. When the island knows the account, it writes [the cookie](#the-cookie-weave-locale). In such an app, **the island also makes the switch:** it writes the account through the app's API first, then the cookie, and loads the page again. A switch that writes only the cookie would be undone by the next page, which goes back to the language of the account.

The lookup cuts a tag from the end. It does not know that `zh-TW` is written in `zh-Hant`. So a locale has **aliases**.

No URL needs a language. An app that wants one URL for each language uses a route such as `[lang]` and reads it in the resolver. A server function and the 404 page have no path parameters. There the cookie and the header decide, so such an app passes the tag to a server function as an argument.

### 3. Only a tag of the app leaves the resolver

A header, a cookie and the answer of the resolver are input. Weave compares them, without case, with the tags and aliases of the app, and gives the tag of the app. So no text of a request reaches HTML, a header, a path or a log. An unknown or a broken value is skipped without a message. Weave reads at most 32 ranges, and no tag of more than 35 characters. `App::locales` panics at the start for a tag that has another character than ASCII letters, digits and `-`.

#### The cookie `weave-locale`

It is a public contract: the server, a script of the browser and a route of `App::merge` can write it.

| Part | Value |
|---|---|
| Name | `weave-locale` |
| Value | a tag of the app, as it is, without quotes or `%XX` |
| `Path` | `/`, also with `base_path` |
| `SameSite` | `Lax` |
| `Secure` | yes on an HTTPS page. For development over plain HTTP, every writer leaves it out |
| `Max-Age` | `31536000`, one year |
| `HttpOnly` | **no** |
| `Domain` | none |

```js
document.cookie = "weave-locale=zh-Hant; Path=/; Max-Age=31536000; SameSite=Lax; Secure";
```

- **Not `HttpOnly`,** because a script [cannot write over](https://www.rfc-editor.org/rfc/rfc6265#section-5.3) an `HttpOnly` cookie. `Cookie::new` sets `HttpOnly`, so the server calls `script_readable`.
- **One `Path` and no `Domain`, for every writer.** Else the browser can hold a second cookie of this name, which the server reads in place of the new one. Two apps on one host share the choice, and each one takes only its own tags.
- **It is safe that anyone on the page can write it.** It is input like a header. The worst value chooses another language of the app, or the next step of the order.
- A route of `App::merge` writes the `set-cookie` header itself: `Cookie` gives its header text only to Weave.

**One reload after the island writes it.** The island compares the language of the account, as a tag of the app and not an alias, with `weave::locale()`. The app keeps its list of tags in code that both sides use. It does not do this on a page whose URL fixes the language. It loads the page again only when all of these are true:

1. The tag is one of the app's, and it is not `weave::locale()`.
2. After the write, `document.cookie` has the value. A blocked cookie stops here.
3. `sessionStorage` has no mark for this tag, and the island can set one. So a server that still answers in another language, for example through the resolver or a proxy, does not make a loop.

The island removes the mark when `weave::locale()` is the tag. This is code of the app. Weave does not reload a page.

### 4. The document says the locale, and both sides read it there

- With `App::locales`, Weave sets `lang`, `dir`, `data-weave-locale` and, with a catalog, `data-weave-catalog` (a hash of it) on `<html>`. They replace what a layout or a `Head` wrote there. A page of the app without `<html>` is then an error: its islands could not know the locale. The built-in 404 and error pages stay English, without these headers and attributes.
- The island reads `data-weave-locale`, not `lang`: a translator of the browser changes `lang`.
- The catalog of the locale is in `<script type="application/json">` in `<head>`, before the loader, as a JSON string with `<` written as `\u003c`. The browser does not run it. So an island has it before it hydrates, without another request. Each page carries the whole catalog, and each reader can see it: put no secret there.
- In the browser, `weave::locale()` and `weave::catalog()` read a signal that lives as long as the page. A later version that changes the locale can so run again the closures that call them.

The attributes of `<html>` are in the frame of [soft navigation](0031-soft-navigation.md). So when its links are built, a link to a page with another locale or catalog loads a whole page.

On the server, `weave::locale()` and `weave::catalog()` work in the whole task of the request: the page function, the layouts, components, islands, the late parts of `<Suspense>` (they run in another task, and Weave sets the value there again), server functions, and the 404 and error pages. They give `None` in a task that the app spawns, in a middleware and in a route of `App::merge`. This is wider than the render call, because a page function and its components run before it.

**A text for another user,** for example a push message, takes the language of the receiver. There `weave::locale()` is `None`, or it is the language of the user who made the request. The app stores the tag of each user, and `Locales::catalog(tag)` gives the catalog of a tag or an alias. This is cheap: the app keeps a clone of its `Locales`.

### 5. A cache gets no page to share

With `App::locales`, each answer of a page or an action, also a redirect and the app's 404 and error pages, gets:

- `content-language` with the tag;
- `cache-control: private, no-cache`, when nothing else set one;
- `vary: cookie, accept-language`, added to the `vary` of the page, when the resolver did not decide. When the resolver reads a header, a page that sets a public `cache-control` also sets the `vary` for it, with `PageResult::header`.

`vary` alone is not enough. [Cloudflare](https://developers.cloudflare.com/cache/concepts/cache-control/) does not use it for this without a setting. [CloudFront](https://docs.aws.amazon.com/AmazonCloudFront/latest/DeveloperGuide/RequestAndResponseBehaviorCustomOrigin.html) removes `Accept-Language` before the server, unless it is set to cache by it. [Google Cloud CDN](https://docs.cloud.google.com/cdn/docs/caching) keeps no response with `vary: cookie`. So a page that a shared cache may keep needs its language in the URL: the resolver reads it, and the page sets its public `cache-control`. A page that does not set a public `cache-control` itself is kept by no shared cache (choice 3).

A static export sends no cookie and no `Accept-Language`, so it has the default locale, and it gets none of these headers. With `[lang]` routes and `StaticSite` entries, the resolver gives each file its language.

For search engines, one URL with a chosen language has no `hreflang`, and a crawler that sends neither header nor cookie reads the default. [Google recommends](https://developers.google.com/search/docs/specialty/international/locale-adaptive-pages) one URL for each language. An app with one URL for each language writes `canonical`, `alternate` and `locale` of [`Metadata`](0004-seo.md) as today.

### 6. A change of the language loads the page again

The first version loads the page again (choice 2). A form posts the choice, the action sets the cookie and redirects, and the next request has the new language. The form has `data-weave-reload`: an enhanced form replaces only `<main>`, so the shell and the catalog would keep the old language.

**One case stays open.** A user changes the language in one tab, and then sends an enhanced form in another, older tab. That page then shows two languages until its next whole load. A check in the form script does not fit: it has 4,096 of its limit of 4,096 bytes. When soft navigation is built, a marked page loads as a whole after a redirect to another language ([decision 22 of ADR 0031](0031-soft-navigation.md)).

**A reload loses unsent text and chosen files.** An app that must keep them saves them first, for example the `File` objects in IndexedDB, and puts them back with `DataTransfer`. Weave does not do this.

A switch without a reload is not in the first version. It can be added later as `weave::set_locale`, which gets the other catalog and keeps the islands. It changes only text in closures, text and attributes alike. An app that wants it writes `{move || text("cart.title")}` then.

### 7. Dates, numbers and plurals

The first render must come from the same Rust code on both sides. The server has no `Intl`, two CLDR versions can give two texts, and the server does not know the time zone of the browser.

- **Plurals** in the first render: the app uses one Rust crate on both sides.
- **Numbers and dates with the settings of the browser:** the server renders a neutral form, or nothing. After the mount, the island formats with `js_sys::Intl`, which adds no locale data to the WASM.
- **Weave builds none of these.**

### 8. An app without locales pays nothing

Only `weave::locale()` and `weave::catalog()` reach the browser code of this ADR. The generated start function does not call them. The checks:

- CI searches the WASM of an example without locales for `data-weave-locale` and finds nothing. It finds it in the example with locales, so the search works.
- The pull request compares the WASM of an example with an island, built from `main` and from the branch on one machine at one path. The size is equal, and the pull request explains any other difference of the bytes. The [Lighthouse limits](0027-lighthouse-check.md) have a margin of 10 %, so they cannot show this.
- A native test compares the response of an app without `App::locales` with the one of before.

## The public API, as a draft

```rust
// src/main.rs, on the server. The catalogs are not in the WASM.
let locales = Locales::new(Locale::new("en").catalog(include_str!("../locales/en.json")))
    .with(
        Locale::new("zh-Hant")
            .alias("zh-TW")
            .alias("zh-HK")
            .catalog(include_str!("../locales/zh-Hant.json")),
    )
    .with(Locale::new("ar").rtl())
    // For routes such as `[lang]/about.rs`.
    .resolve(|request| request.param("lang").map(str::to_owned));
let app = my_app::app().locales(locales.clone());

// For a text to another user. A `Locale::catalog` text is `&'static str`.
let catalog: Option<&'static str> = locales.catalog(&receiver.locale);
```

```rust
// Code of the app, for both sides. weave::catalog() is Option<&'static str>.
fn text(key: &str) -> String {
    // Parse weave::catalog() one time for each weave::locale().
}

#[island]
pub fn Cart() -> View {
    view! { <h1>{text("cart.title")}</h1> }
}
```

```rust
// The action of the switch. weave::locale() is Option<&'static str>.
pub async fn action(request: PageRequest) -> PageResult {
    let tag = request.form("locale").unwrap_or_default();
    let year = Duration::from_secs(365 * 24 * 60 * 60);
    let cookie = Cookie::new("weave-locale", tag).max_age(year).script_readable();
    PageResult::Redirect("/settings".into()).cookie(cookie)
}
```

`PageRequest::locale()` gives the same as `weave::locale()`.

## Not in the first version

- A message syntax, typed keys, plural, number and date formats.
- A switch without a reload, and keeping unsent text through one.
- Routes, `hreflang` and `og:locale` that Weave makes from the locales.
- A manifest in more than one language.
- A translation of the texts of Weave and `weave-surface`: the built-in 404 and error pages, "This part could not be loaded.", the messages of server functions and the default labels of components. An app has its own 404 and error pages, and passes the labels that have an option. A code field in `ServerFnError` is a separate question.
- Two catalogs for one page, or a catalog in a hashed file. Each page carries the whole catalog of its locale.

## Issues and their acceptance criteria

They are sub-issues of [#168](https://github.com/chrischeng-c4/weave/issues/168). None is opened until an app needs a translation (choice 4), and [issue 173](https://github.com/chrischeng-c4/weave/issues/173) stays open until then. The order is A, B, C.

**A. The server chooses the locale** (decisions 2 to 5)

- [ ] Native tests: each step of the order, the resolver over the cookie, an alias, the lookup, weights and `q=0`, and unknown, broken and too long values.
- [ ] A test sends markup in `Accept-Language`, and markup and `%0A` in the cookie, which Weave decodes. It is in no part of the response, and the next step of the order decides.
- [ ] `Locales::catalog` gives the catalog of a tag and of an alias, and `None` for another value.
- [ ] `App::locales` panics for a declared tag with another character.
- [ ] `<html>` has the attributes on a page and on the app's 404 and error pages, they replace those of the layout, and a right-to-left locale has `dir="rtl"`.
- [ ] A page without `<html>` is an error. A built-in page has no `content-language`.
- [ ] `weave::locale()` is right in a page function, a component, an island, a late part and a server function, with two requests at the same time.
- [ ] The headers of decision 5 are there on a view and a redirect. A `cache-control` of the page or of a session wins. There is no `vary` when the resolver decided. An export has none of the headers.

**B. The island has the same locale and catalog** (decisions 1, 4 and 8)

- [ ] An example has two locales, a text with an argument, a static text and a text in a closure, which gets the value of the browser. In Chromium, for each locale and for an unknown tag, which gets the default, the text of the island is the same before and after hydration, and the nodes are the same nodes.
- [ ] A catalog and an argument with `</script>` and markup show as text.
- [ ] The three checks of decision 8.

**C. A change of the language** (decisions 6 and 7)

- [ ] In Chromium, with and without JavaScript, a choice changes the server text and the island text on the next page.
- [ ] In Chromium, a script writes over the cookie that the action set, and the next request has that language.
- [ ] The example island reloads one time for another language of the account. When the resolver keeps the old language, it does not reload a second time. A switch that the island makes is still there after the next load.

C also writes the guide in the README: the switch, the cookie, a date in the time zone of the browser, and the cache and search rules.

Weave logs no warning for a difference in hydration, so the criterion "zero hydration mismatch warnings" of issue 173 is tested as the first line of B.

## Consequences

- Each page of an app with a catalog is larger by the catalog.
- A page of an app with locales is not in a shared cache without a setting of the app.
- A wrong key shows at run time. The app tests its catalogs.
- After a new version, an island of an old page can lack a text of a new answer to a form. The next whole load ends that ([ADR 0026](0026-new-version-signal.md)).

## Choices of the maintainer

The maintainer took the first way in each case on 2026-12-25.

| Choice | Accepted | The other ways |
|---|---|---|
| **1. Who puts a value into a translated sentence** (decision 1) | The app. Weave carries the catalog of one locale | A small `{name}` helper in Weave, or Weave built on Fluent |
| **2. A change of the language** (decision 6) | The page loads again. A switch without a reload can be added later | A switch without a reload in the first version |
| **3. Shared caches** (decision 5) | A shared cache keeps no page unless the app says so | Only `vary`, which some CDNs ignore, or no cache at all, also not in the browser |
| **4. When it is built** | When an app needs a translation. No issue is opened before | Part A now, or all three parts now |
