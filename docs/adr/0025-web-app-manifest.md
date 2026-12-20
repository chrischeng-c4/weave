# ADR 0025: an app on the home screen: web manifest, icons and head elements

Status: accepted (2026-12-20, [issue 120](https://github.com/chrischeng-c4/weave/issues/120))

## Context

To be put on the home screen of a phone with its own name and icon, an app needs a web manifest, icons of certain sizes and a few elements in `<head>`. An app wrote all of them by hand, and a missing one gave no message.

## Decisions

### What an app writes

```rust
use weave::WebApp;

app().web_app(
    WebApp::new("Example Tasks")
        .short_name("Tasks")
        .description("Tasks for a team")
        .theme_color("#2456a6")
        .theme_color_dark("#10141c")
        .background_color("#ffffff")
        .icon("/icons/app-192.png")
        .icon("/icons/app-512.png")
        .maskable_icon("/icons/maskable-512.png")
        .apple_touch_icon("/icons/apple-180.png"),
)
```

1. **One value with all of it.** Also `start_url` (at the start `/`), `display` (`Display`, at the start `Standalone`) and `lang`. A path is a path of this app, without the base path.
2. **`id` and `scope` of the manifest are the base path with `/`.** A later change of `start_url` then does not make a second app, and a `start_url` below a folder does not put the other pages outside the app. `start_url` gets the base path.
3. **The app gives the image files.** Weave does not make a PNG from an SVG: that needs a renderer with fonts, and a maskable icon needs a design with a safe area, not only another size.
4. **Weave reads the type and the size from the file,** so the app does not write them. It adds no dependency for this.

### The icons

5. An icon is a file of `public/` with a name that ends in `.png` or `.svg` (lower case, as the server picks the `content-type` by it), and the content must fit the name. A PNG has the signature, an `IHDR` chunk first and an `IEND` chunk last, and it is square. The first element of an SVG is `<svg>`, after comments, an XML declaration or a DOCTYPE, within the first 4096 bytes; its size is `any`.
6. The file is input that nobody checked. Weave opens only a regular file, and reads at most 4096 bytes at its start and 12 at its end. A cut or broken file is a problem, never a panic. Weave does not decode the pixels, so it cannot see a damaged image between the two ends.
7. The icons of `icon` have the purpose `any`, and those of `maskable_icon` the purpose `maskable`. Among the `any` icons there must be a PNG of 192 x 192 and a PNG of 512 x 512, because [Chrome](https://web.dev/articles/install-criteria) asks for "a 192px and a 512px icon" ([MDN](https://developer.mozilla.org/en-US/docs/Web/Progressive_web_apps/Guides/Making_PWAs_installable) says the same). A maskable icon does not count for this. The important part of a maskable icon is in the circle with the radius of 40 % of its width ([web.dev](https://web.dev/articles/maskable-icon), [specification](https://www.w3.org/TR/appmanifest/)); Weave cannot check that.
8. `apple_touch_icon` is a PNG of 180 x 180. This is a rule of Weave: the [archived Apple document](https://developer.apple.com/library/archive/documentation/AppleApplications/Reference/SafariWebContent/ConfiguringWebApplications/ConfiguringWebApplications.html) names PNG and uses `180x180` only as one example, and the present guideline page could not be read. iOS uses this element before the icons of the manifest, and the manifest icons without it ([WebKit](https://webkit.org/blog/12445/new-webkit-features-in-safari-15-4/)). The app does not have to give it.

### Problems

9. Reported: an icon path that is not a file of `public/` or cannot be read, the type, the size and the shape of rules 5 to 8, a missing 192 or 512 icon, a color that is not `#rgb`, `#rgba`, `#rrggbb` or `#rrggbbaa`, an empty name, and a `start_url` that is not a path of this app.
10. A server writes all of them to standard error when `App::into_router` runs, and leaves out what has the problem. `start_url` becomes `/`. A static export writes nothing and lists them with its other problems. The files are read at that time only: after a change of an icon's size, start the server again.

### The manifest

11. It is `/manifest.webmanifest`, `application/manifest+json`, with a weak `etag` from its content and `cache-control: no-cache`. The icons have their hashed URLs ([ADR 0022](0022-hashed-static-files.md)), so a new icon gets a new URL. A static export writes the hashed files.
12. **A real file `public/manifest.webmanifest` wins,** with a message. Weave still writes the elements of `<head>`. (This differs from `/robots.txt`, where `Site::robots` wins over the file.) A page or a route of `App::merge` with the same path is an error of axum, as for `/sitemap.xml`.
13. It goes through the middleware of the app, and `Site` adds `x-robots-tag` as for every response. A browser fetches a manifest [without credentials](https://developer.mozilla.org/en-US/docs/Web/Manifest) unless the link has `crossorigin="use-credentials"`, which Weave does not add. A middleware that asks for a login must let it pass.
14. With `Csp`, the directive `manifest-src` comes from `default-src 'self'`, so the policy of Weave allows the manifest and the icons.

### `<head>`

15. `<link rel="manifest">`, `<meta name="theme-color">` and `<link rel="apple-touch-icon">`. With a dark color there are two `theme-color` elements with `media="(prefers-color-scheme: light)"` and `"(prefers-color-scheme: dark)"` ([MDN](https://developer.mozilla.org/en-US/docs/Web/HTML/Reference/Elements/meta/name/theme-color)); the one of a color that is not given is not there. No `<link rel="icon">`: an app has that already.
16. **An element of the app is a default.** Weave writes each of the three kinds only when the document has no element of that kind, from a `Head` or written directly in `<head>`. So the layout or a page wins, also with one `theme-color` against two. `Head` alone cannot do this: a `<link rel="manifest">` has no key.
17. A document without `<head>` gets none of them.

### Development mode

18. `App::dev` uses the plain names of the icons, as for all of `public/`.

### `theme-color` of the app ([issue 131](https://github.com/chrischeng-c4/weave/issues/131))

19. A browser takes the first `theme-color` whose `media` matches. So the elements of one source stay together, and those of a later source replace all of them. A source is the `<head>` of the layout as written, or one `Head`; a `Head` inside a `Head` belongs to the outer one. The order of the sources is the one of `Head`: the outer layout, the inner layouts, the page.
20. Inside one source there is one element for each `media`, in their order. No `media` is a value too, so a fallback can follow the elements with `media`. The same `media` twice keeps the last one.
21. Matching by `media` alone, without the source, would be wrong: a page with one `theme-color` would not take the place of the two of a layout.

## Consequences

- An app without `web_app` sends the same bytes as before.
- The manifest has one `theme_color`, the light one. A dark color changes only the elements of `<head>`.

## What was checked, and what was not

A headless Chrome reads the manifest of `examples/guide` without an error and reports no installability error. Nobody has put an app on the home screen of a real iPhone or Android phone, so the look of the icons there, the mask of a maskable icon and transparency on iOS are not checked.

## Not in this work

A service worker, offline pages and push messages ([issue 121](https://github.com/chrischeng-c4/weave/issues/121)), making icons, more than one language, screenshots and shortcuts in the manifest. The signal for a new version came after this work: see [ADR 0026](0026-new-version-signal.md).
